//! Non-blocking Lidgren UDP server and per-peer connection state machine.
//!
//! Implements RobustToolbox's Lidgren wire handshake (`Connect` ->
//! `ConnectResponse` -> `ConnectionEstablished`), `Ping`/`Pong` keepalive &
//! RTT tracking, batched `Acknowledge`, 32-channel `ReliableOrdered`,
//! `ReliableSequenced`, `ReliableUnordered`, `UnreliableSequenced`,
//! `Unreliable`, fragmentation, idle timeout, `Disconnect`, `ExpandMtuRequest`,
//! and transparent per-peer AEAD encryption for `Data` messages.

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use crypto_box::aead::rand_core::RngCore;
use crypto_box::aead::OsRng;

use crate::bitbuf::{BitReader, BitWriter};
use crate::crypto::NetEncryption;

use super::fragment::{
    fragment_payload, needs_fragmentation, next_fragment_group_id, FragmentReassembler,
    DEFAULT_IPV4_MTU, DEFAULT_IPV6_MTU,
};
use super::packet::{
    decode_datagram, encode_datagrams, relative_sequence_number, LidgrenFrame, NetDeliveryMethod,
    NetMessageType, FRAME_HEADER_BYTES, NUM_CHANNELS, NUM_SEQUENCE_NUMBERS,
};

/// Default RobustToolbox Lidgren application identifier.
pub const DEFAULT_APP_ID: &str = "RobustToolbox";

/// Sliding send/receive window size for reliable channels (`Lidgren.Network`).
pub const RELIABLE_WINDOW_SIZE: usize = 64;

/// Default peer idle timeout (15 seconds).
pub const DEFAULT_CONNECTION_TIMEOUT: Duration = Duration::from_secs(15);

/// Default server keepalive ping interval (4 seconds).
pub const DEFAULT_PING_INTERVAL: Duration = Duration::from_secs(4);

/// Default incomplete handshake timeout (10 seconds).
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Unique server-assigned identifier for a connected Lidgren peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PeerId(pub u64);

/// Configuration for [`LidgrenServer`].
#[derive(Debug, Clone)]
pub struct LidgrenConfig {
    pub app_id: String,
    pub server_uid: i64,
    pub default_ipv4_mtu: usize,
    pub default_ipv6_mtu: usize,
    pub connection_timeout: Duration,
    pub handshake_timeout: Duration,
    pub ping_interval: Duration,
    pub max_peers: usize,
}

impl Default for LidgrenConfig {
    fn default() -> Self {
        let mut uid_bytes = [0u8; 8];
        OsRng.fill_bytes(&mut uid_bytes);
        Self {
            app_id: DEFAULT_APP_ID.to_string(),
            server_uid: i64::from_le_bytes(uid_bytes),
            default_ipv4_mtu: DEFAULT_IPV4_MTU,
            default_ipv6_mtu: DEFAULT_IPV6_MTU,
            connection_timeout: DEFAULT_CONNECTION_TIMEOUT,
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            ping_interval: DEFAULT_PING_INTERVAL,
            max_peers: 256,
        }
    }
}

/// High-level events emitted by [`LidgrenServer::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LidgrenEvent {
    Connected {
        peer_id: PeerId,
        addr: SocketAddr,
        remote_uid: i64,
        hail: Vec<u8>,
    },
    Data {
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: Vec<u8>,
        bit_len: usize,
    },
    Disconnected {
        peer_id: PeerId,
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerState {
    RespondedConnect,
    Connected,
}

#[derive(Debug, Clone)]
struct QueuedReliableFrame {
    is_fragment: bool,
    payload_bit_len: u16,
    payload: Vec<u8>,
}

#[derive(Debug, Clone)]
struct InFlightFrame {
    frame: LidgrenFrame,
    sent_at: Instant,
    last_resend: Instant,
    send_count: u32,
    acked: bool,
}

#[derive(Debug)]
struct ReliableSender {
    msg_type: NetMessageType,
    window_start: u16,
    next_seq: u16,
    in_flight: Vec<Option<InFlightFrame>>,
    queued: VecDeque<QueuedReliableFrame>,
}

impl ReliableSender {
    fn new(msg_type: NetMessageType) -> Self {
        Self {
            msg_type,
            window_start: 0,
            next_seq: 0,
            in_flight: vec![None; RELIABLE_WINDOW_SIZE],
            queued: VecDeque::new(),
        }
    }

    fn enqueue(&mut self, frame: QueuedReliableFrame, now: Instant, out: &mut Vec<LidgrenFrame>) {
        self.queued.push_back(frame);
        self.pump_window(now, out);
    }

    fn pump_window(&mut self, now: Instant, out: &mut Vec<LidgrenFrame>) {
        while (relative_sequence_number(self.next_seq, self.window_start) as usize)
            < RELIABLE_WINDOW_SIZE
        {
            let Some(q) = self.queued.pop_front() else {
                break;
            };
            let seq = self.next_seq;
            self.next_seq = (self.next_seq + 1) % NUM_SEQUENCE_NUMBERS;
            let frame = LidgrenFrame {
                msg_type: self.msg_type,
                is_fragment: q.is_fragment,
                seq,
                payload_bit_len: q.payload_bit_len,
                payload: q.payload,
            };
            let slot = (seq as usize) % RELIABLE_WINDOW_SIZE;
            self.in_flight[slot] = Some(InFlightFrame {
                frame: frame.clone(),
                sent_at: now,
                last_resend: now,
                send_count: 1,
                acked: false,
            });
            out.push(frame);
        }
    }

    /// Mark `seq` as acknowledged. Returns an RTT sample if this packet was never retransmitted.
    fn on_ack(&mut self, seq: u16, now: Instant, out: &mut Vec<LidgrenFrame>) -> Option<Duration> {
        let rel = relative_sequence_number(seq, self.window_start);
        if rel < 0 || (rel as usize) >= RELIABLE_WINDOW_SIZE {
            return None;
        }
        let slot = (seq as usize) % RELIABLE_WINDOW_SIZE;
        let mut rtt_sample = None;
        if let Some(entry) = self.in_flight[slot].as_mut() {
            if entry.frame.seq == seq && !entry.acked {
                entry.acked = true;
                if entry.send_count == 1 {
                    rtt_sample = Some(now.saturating_duration_since(entry.sent_at));
                }
            }
        }

        while self.window_start != self.next_seq {
            let head_slot = (self.window_start as usize) % RELIABLE_WINDOW_SIZE;
            let can_advance = self.in_flight[head_slot]
                .as_ref()
                .is_some_and(|e| e.frame.seq == self.window_start && e.acked);
            if can_advance {
                self.in_flight[head_slot] = None;
                self.window_start = (self.window_start + 1) % NUM_SEQUENCE_NUMBERS;
            } else {
                break;
            }
        }

        self.pump_window(now, out);
        rtt_sample
    }

    fn collect_retransmits(
        &mut self,
        now: Instant,
        resend_delay: Duration,
        out: &mut Vec<LidgrenFrame>,
    ) {
        let mut seq = self.window_start;
        while seq != self.next_seq {
            let slot = (seq as usize) % RELIABLE_WINDOW_SIZE;
            if let Some(entry) = self.in_flight[slot].as_mut() {
                if !entry.acked && now.saturating_duration_since(entry.last_resend) >= resend_delay
                {
                    entry.last_resend = now;
                    entry.send_count = entry.send_count.saturating_add(1);
                    out.push(entry.frame.clone());
                }
            }
            seq = (seq + 1) % NUM_SEQUENCE_NUMBERS;
        }
    }
}

#[derive(Debug)]
struct ReliableOrderedReceiver {
    window_start: u16,
    early_received: Vec<Option<LidgrenFrame>>,
}

impl ReliableOrderedReceiver {
    fn new() -> Self {
        Self {
            window_start: 0,
            early_received: vec![None; RELIABLE_WINDOW_SIZE],
        }
    }

    /// Returns `(should_ack, released_frames_in_order)`.
    fn receive(&mut self, frame: LidgrenFrame) -> (bool, Vec<LidgrenFrame>) {
        let rel = relative_sequence_number(frame.seq, self.window_start);
        if rel >= RELIABLE_WINDOW_SIZE as i32 {
            // Outside our receive window: cannot buffer, do not ACK.
            return (false, Vec::new());
        }
        if rel < 0 {
            // Duplicate / already delivered: still ACK so sender stops retransmitting.
            return (true, Vec::new());
        }
        if rel == 0 {
            let mut released = vec![frame];
            self.window_start = (self.window_start + 1) % NUM_SEQUENCE_NUMBERS;
            loop {
                let slot = (self.window_start as usize) % RELIABLE_WINDOW_SIZE;
                let matches = self.early_received[slot]
                    .as_ref()
                    .is_some_and(|f| f.seq == self.window_start);
                if matches {
                    let buffered = self.early_received[slot].take().unwrap();
                    released.push(buffered);
                    self.window_start = (self.window_start + 1) % NUM_SEQUENCE_NUMBERS;
                } else {
                    break;
                }
            }
            (true, released)
        } else {
            let slot = (frame.seq as usize) % RELIABLE_WINDOW_SIZE;
            if self.early_received[slot]
                .as_ref()
                .is_none_or(|f| f.seq != frame.seq)
            {
                self.early_received[slot] = Some(frame);
            }
            (true, Vec::new())
        }
    }
}

#[derive(Debug)]
struct ReliableUnorderedReceiver {
    window_start: u16,
    early_received: [bool; RELIABLE_WINDOW_SIZE],
}

impl ReliableUnorderedReceiver {
    fn new() -> Self {
        Self {
            window_start: 0,
            early_received: [false; RELIABLE_WINDOW_SIZE],
        }
    }

    /// Returns `(should_ack, should_deliver)`.
    fn receive(&mut self, seq: u16) -> (bool, bool) {
        let rel = relative_sequence_number(seq, self.window_start);
        if rel >= RELIABLE_WINDOW_SIZE as i32 {
            return (false, false);
        }
        if rel < 0 {
            return (true, false);
        }
        if rel == 0 {
            self.window_start = (self.window_start + 1) % NUM_SEQUENCE_NUMBERS;
            loop {
                let slot = (self.window_start as usize) % RELIABLE_WINDOW_SIZE;
                if self.early_received[slot] {
                    self.early_received[slot] = false;
                    self.window_start = (self.window_start + 1) % NUM_SEQUENCE_NUMBERS;
                } else {
                    break;
                }
            }
            (true, true)
        } else {
            let slot = (seq as usize) % RELIABLE_WINDOW_SIZE;
            if self.early_received[slot] {
                (true, false)
            } else {
                self.early_received[slot] = true;
                (true, true)
            }
        }
    }
}

/// Per-client Lidgren connection state.
#[derive(Debug)]
pub struct LidgrenPeer {
    id: PeerId,
    addr: SocketAddr,
    remote_uid: i64,
    hail: Vec<u8>,
    state: PeerState,
    mtu: usize,
    created_at: Instant,
    last_heard: Instant,
    last_ping_sent: Instant,
    next_ping_number: u8,
    pending_ping: Option<(u8, Instant)>,
    rtt_secs: f64,
    has_rtt_sample: bool,
    next_frag_group_id: u16,
    reassembler: FragmentReassembler,
    encryption: Option<NetEncryption>,
    decrypt_errors: u64,

    // Outgoing channels
    unreliable_seq_send: [u16; NUM_CHANNELS as usize],
    rel_unordered_send: ReliableSender,
    rel_sequenced_send: [Option<Box<ReliableSender>>; NUM_CHANNELS as usize],
    rel_ordered_send: [Option<Box<ReliableSender>>; NUM_CHANNELS as usize],

    // Incoming channels
    unreliable_seq_recv: [Option<u16>; NUM_CHANNELS as usize],
    rel_unordered_recv: ReliableUnorderedReceiver,
    rel_sequenced_recv: [u16; NUM_CHANNELS as usize],
    rel_ordered_recv: [Option<Box<ReliableOrderedReceiver>>; NUM_CHANNELS as usize],

    // Pending frames to transmit on next flush
    pending_acks: Vec<(u8, u16)>,
    outgoing_frames: Vec<LidgrenFrame>,
}

impl LidgrenPeer {
    fn new(id: PeerId, addr: SocketAddr, remote_uid: i64, hail: Vec<u8>, mtu: usize, now: Instant) -> Self {
        Self {
            id,
            addr,
            remote_uid,
            hail,
            state: PeerState::RespondedConnect,
            mtu,
            created_at: now,
            last_heard: now,
            last_ping_sent: now,
            next_ping_number: 0,
            pending_ping: None,
            rtt_secs: 0.050,
            has_rtt_sample: false,
            next_frag_group_id: 0,
            reassembler: FragmentReassembler::default(),
            encryption: None,
            decrypt_errors: 0,
            unreliable_seq_send: [0; NUM_CHANNELS as usize],
            rel_unordered_send: ReliableSender::new(NetMessageType::UserReliableUnordered),
            rel_sequenced_send: std::array::from_fn(|_| None),
            rel_ordered_send: std::array::from_fn(|_| None),
            unreliable_seq_recv: [None; NUM_CHANNELS as usize],
            rel_unordered_recv: ReliableUnorderedReceiver::new(),
            rel_sequenced_recv: [0; NUM_CHANNELS as usize],
            rel_ordered_recv: std::array::from_fn(|_| None),
            pending_acks: Vec::new(),
            outgoing_frames: Vec::new(),
        }
    }

    #[inline]
    pub fn id(&self) -> PeerId {
        self.id
    }

    #[inline]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    #[inline]
    pub fn remote_uid(&self) -> i64 {
        self.remote_uid
    }

    #[inline]
    pub fn mtu(&self) -> usize {
        self.mtu
    }

    #[inline]
    pub fn rtt(&self) -> Duration {
        Duration::from_secs_f64(self.rtt_secs.max(0.0))
    }

    #[inline]
    pub fn is_connected(&self) -> bool {
        self.state == PeerState::Connected
    }

    #[inline]
    pub fn is_encrypted(&self) -> bool {
        self.encryption.is_some()
    }

    /// Number of incoming Data packets dropped due to AEAD decrypt/replay failure.
    #[inline]
    pub fn decrypt_errors(&self) -> u64 {
        self.decrypt_errors
    }

    /// Enable transparent AEAD XChaCha20-Poly1305 encryption for all subsequent
    /// incoming and outgoing Data messages on this peer (library control frames
    /// remain unencrypted).
    pub fn enable_encryption(&mut self, encryption: NetEncryption) {
        self.encryption = Some(encryption);
    }

    fn update_rtt(&mut self, sample: Duration) {
        let s = sample.as_secs_f64().clamp(0.0001, 5.0);
        if !self.has_rtt_sample {
            self.rtt_secs = s;
            self.has_rtt_sample = true;
        } else {
            self.rtt_secs = self.rtt_secs * 0.7 + s * 0.3;
        }
    }

    fn resend_delay(&self) -> Duration {
        let secs = (2.0 * self.rtt_secs + 0.025).max(0.050);
        Duration::from_secs_f64(secs)
    }

    fn reliable_sender_mut(&mut self, msg_type: NetMessageType) -> Option<&mut ReliableSender> {
        match msg_type {
            NetMessageType::UserReliableUnordered => Some(&mut self.rel_unordered_send),
            NetMessageType::UserReliableSequenced(ch) => {
                let slot = &mut self.rel_sequenced_send[ch as usize];
                Some(slot.get_or_insert_with(|| Box::new(ReliableSender::new(msg_type))))
            }
            NetMessageType::UserReliableOrdered(ch) => {
                let slot = &mut self.rel_ordered_send[ch as usize];
                Some(slot.get_or_insert_with(|| Box::new(ReliableSender::new(msg_type))))
            }
            _ => None,
        }
    }

    fn queue_application_message(
        &mut self,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
        now: Instant,
    ) -> Result<()> {
        let msg_type = NetMessageType::from_delivery(method, channel)?;
        let required_bytes = payload_bits.div_ceil(8);
        if payload.len() < required_bytes {
            bail!(
                "send payload length {} smaller than {} bytes needed for {} bits",
                payload.len(),
                required_bytes,
                payload_bits
            );
        }

        // Encrypt application data BEFORE Lidgren fragmentation (matching RobustToolbox NetManager).
        let (wire_bytes, wire_bits): (Vec<u8>, usize) = if let Some(enc) = self.encryption.as_mut() {
            let ct = enc.encrypt(&payload[..required_bytes])?;
            let bits = ct.len() * 8;
            (ct, bits)
        } else {
            (payload[..required_bytes].to_vec(), payload_bits)
        };

        let pieces: Vec<(bool, u16, Vec<u8>)> = if needs_fragmentation(wire_bits, self.mtu) {
            let group_id = next_fragment_group_id(&mut self.next_frag_group_id);
            let frags = fragment_payload(group_id, &wire_bytes, wire_bits, self.mtu)?;
            frags
                .into_iter()
                .map(|f| (true, f.payload_bit_len, f.payload))
                .collect()
        } else {
            vec![(false, wire_bits as u16, wire_bytes)]
        };

        match method {
            NetDeliveryMethod::Unreliable => {
                for (is_fragment, bit_len, data) in pieces {
                    self.outgoing_frames.push(LidgrenFrame {
                        msg_type,
                        is_fragment,
                        seq: 0,
                        payload_bit_len: bit_len,
                        payload: data,
                    });
                }
            }
            NetDeliveryMethod::UnreliableSequenced => {
                for (is_fragment, bit_len, data) in pieces {
                    let seq = self.unreliable_seq_send[channel as usize];
                    self.unreliable_seq_send[channel as usize] = (seq + 1) % NUM_SEQUENCE_NUMBERS;
                    self.outgoing_frames.push(LidgrenFrame {
                        msg_type,
                        is_fragment,
                        seq,
                        payload_bit_len: bit_len,
                        payload: data,
                    });
                }
            }
            NetDeliveryMethod::ReliableUnordered
            | NetDeliveryMethod::ReliableSequenced
            | NetDeliveryMethod::ReliableOrdered => {
                // Split borrow: temporarily move outgoing_frames out, enqueue into sender, restore.
                let mut out = std::mem::take(&mut self.outgoing_frames);
                let sender = self
                    .reliable_sender_mut(msg_type)
                    .expect("reliable delivery always maps to a ReliableSender");
                for (is_fragment, bit_len, data) in pieces {
                    sender.enqueue(
                        QueuedReliableFrame {
                            is_fragment,
                            payload_bit_len: bit_len,
                            payload: data,
                        },
                        now,
                        &mut out,
                    );
                }
                self.outgoing_frames = out;
            }
        }
        Ok(())
    }

    fn drain_acks_into_outgoing(&mut self) {
        if self.pending_acks.is_empty() {
            return;
        }
        let max_per_frame = (self.mtu.saturating_sub(FRAME_HEADER_BYTES) / 3).max(1);
        let acks = std::mem::take(&mut self.pending_acks);
        for chunk in acks.chunks(max_per_frame) {
            let mut buf = Vec::with_capacity(chunk.len() * 3);
            for &(orig_type, seq) in chunk {
                buf.push(orig_type);
                buf.extend_from_slice(&seq.to_le_bytes());
            }
            let bit_len = (chunk.len() * 24) as u16;
            self.outgoing_frames.push(LidgrenFrame {
                msg_type: NetMessageType::Acknowledge,
                is_fragment: false,
                seq: 0,
                payload_bit_len: bit_len,
                payload: buf,
            });
        }
    }

    fn collect_all_retransmits(&mut self, now: Instant) {
        let delay = self.resend_delay();
        let mut out = std::mem::take(&mut self.outgoing_frames);
        self.rel_unordered_send
            .collect_retransmits(now, delay, &mut out);
        for sender in self.rel_sequenced_send.iter_mut().flatten() {
            sender.collect_retransmits(now, delay, &mut out);
        }
        for sender in self.rel_ordered_send.iter_mut().flatten() {
            sender.collect_retransmits(now, delay, &mut out);
        }
        self.outgoing_frames = out;
    }

    fn handle_ack_frame(&mut self, frame: &LidgrenFrame, now: Instant) {
        let count = (frame.payload_bit_len as usize) / 24;
        if frame.payload.len() < count * 3 {
            return;
        }
        let mut out = std::mem::take(&mut self.outgoing_frames);
        let mut rtt_samples = Vec::new();
        for i in 0..count {
            let off = i * 3;
            let orig_byte = frame.payload[off];
            let seq = u16::from_le_bytes([frame.payload[off + 1], frame.payload[off + 2]]);
            if let Ok(orig_type) = NetMessageType::from_u8(orig_byte) {
                if let Some(sender) = self.reliable_sender_mut(orig_type) {
                    if let Some(rtt) = sender.on_ack(seq, now, &mut out) {
                        rtt_samples.push(rtt);
                    }
                }
            }
        }
        self.outgoing_frames = out;
        for sample in rtt_samples {
            self.update_rtt(sample);
        }
    }

    fn release_data_frame(
        &mut self,
        frame: LidgrenFrame,
        now: Instant,
        events: &mut Vec<LidgrenEvent>,
    ) {
        let Some((method, channel)) = frame.msg_type.delivery_method_and_channel() else {
            return;
        };

        let (payload, bit_len) = if frame.is_fragment {
            match self
                .reassembler
                .insert(&frame.payload, frame.payload_bit_len, now)
            {
                Ok(Some(reassembled)) => (reassembled.payload, reassembled.bit_len),
                Ok(None) => return,
                Err(_) => return,
            }
        } else {
            (frame.payload, frame.payload_bit_len as usize)
        };

        let (final_payload, final_bit_len) = if let Some(enc) = self.encryption.as_mut() {
            match enc.decrypt(&payload) {
                Ok(plain) => {
                    let bits = plain.len() * 8;
                    (plain, bits)
                }
                Err(_) => {
                    self.decrypt_errors = self.decrypt_errors.saturating_add(1);
                    return;
                }
            }
        } else {
            (payload, bit_len)
        };

        events.push(LidgrenEvent::Data {
            peer_id: self.id,
            method,
            channel,
            payload: final_payload,
            bit_len: final_bit_len,
        });
    }

    fn handle_user_frame(
        &mut self,
        frame: LidgrenFrame,
        now: Instant,
        events: &mut Vec<LidgrenEvent>,
    ) {
        match frame.msg_type {
            NetMessageType::UserUnreliable => {
                // RobustToolbox Lidgren runs with SuppressUnreliableUnorderedAcks == false,
                // enforcing a 128-packet flow-control window on NetUnreliableSenderChannel
                // (including client MsgStateAck). Match NetUnreliableUnorderedReceiver.cs:18.
                self.pending_acks
                    .push((frame.msg_type.to_u8(), frame.seq));
                self.release_data_frame(frame, now, events);
            }
            NetMessageType::UserSequenced(ch) => {
                // Match NetUnreliableSequencedReceiver.cs:19 — always ACK even when late/dropped.
                self.pending_acks
                    .push((frame.msg_type.to_u8(), frame.seq));
                let last = &mut self.unreliable_seq_recv[ch as usize];
                let accept = match *last {
                    None => true,
                    Some(prev) => relative_sequence_number(frame.seq, prev) > 0,
                };
                if accept {
                    *last = Some(frame.seq);
                    self.release_data_frame(frame, now, events);
                }
            }
            NetMessageType::UserReliableUnordered => {
                let (should_ack, should_deliver) = self.rel_unordered_recv.receive(frame.seq);
                if should_ack {
                    self.pending_acks
                        .push((frame.msg_type.to_u8(), frame.seq));
                }
                if should_deliver {
                    self.release_data_frame(frame, now, events);
                }
            }
            NetMessageType::UserReliableSequenced(ch) => {
                let win_start = &mut self.rel_sequenced_recv[ch as usize];
                let rel = relative_sequence_number(frame.seq, *win_start);
                if rel < RELIABLE_WINDOW_SIZE as i32 {
                    self.pending_acks
                        .push((frame.msg_type.to_u8(), frame.seq));
                    if rel >= 0 {
                        *win_start = (frame.seq + 1) % NUM_SEQUENCE_NUMBERS;
                        self.release_data_frame(frame, now, events);
                    }
                }
            }
            NetMessageType::UserReliableOrdered(ch) => {
                let receiver = self.rel_ordered_recv[ch as usize]
                    .get_or_insert_with(|| Box::new(ReliableOrderedReceiver::new()));
                let orig_type = frame.msg_type.to_u8();
                let seq = frame.seq;
                let (should_ack, released) = receiver.receive(frame);
                if should_ack {
                    self.pending_acks.push((orig_type, seq));
                }
                for rel_frame in released {
                    self.release_data_frame(rel_frame, now, events);
                }
            }
            _ => {}
        }
    }
}

/// Non-blocking clean-room Lidgren UDP server.
pub struct LidgrenServer {
    socket: UdpSocket,
    config: LidgrenConfig,
    start_time: Instant,
    next_peer_id: u64,
    peers: HashMap<PeerId, LidgrenPeer>,
    addr_to_peer: HashMap<SocketAddr, PeerId>,
    recv_buf: Vec<u8>,
}

impl LidgrenServer {
    /// Bind a non-blocking UDP socket on `addr` and initialize the Lidgren server.
    pub fn bind(addr: SocketAddr, config: LidgrenConfig) -> Result<Self> {
        let socket = UdpSocket::bind(addr)
            .with_context(|| format!("failed to bind Lidgren UDP socket on {addr}"))?;
        Self::from_socket(socket, config)
    }

    /// Wrap an existing `UdpSocket` (switches it to non-blocking mode).
    pub fn from_socket(socket: UdpSocket, config: LidgrenConfig) -> Result<Self> {
        socket
            .set_nonblocking(true)
            .context("failed to set Lidgren UDP socket non-blocking")?;
        Ok(Self {
            socket,
            config,
            start_time: Instant::now(),
            next_peer_id: 1,
            peers: HashMap::new(),
            addr_to_peer: HashMap::new(),
            recv_buf: vec![0u8; 65_536],
        })
    }

    /// Bound local UDP address.
    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.socket.local_addr()?)
    }

    /// Number of currently tracked peers (connecting + connected).
    #[inline]
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// Immutable reference to a peer by ID.
    #[inline]
    pub fn peer(&self, peer_id: PeerId) -> Option<&LidgrenPeer> {
        self.peers.get(&peer_id)
    }

    /// Mutable reference to a peer by ID.
    #[inline]
    pub fn peer_mut(&mut self, peer_id: PeerId) -> Option<&mut LidgrenPeer> {
        self.peers.get_mut(&peer_id)
    }

    /// Enable AEAD transport encryption on an existing peer.
    pub fn enable_encryption(&mut self, peer_id: PeerId, encryption: NetEncryption) -> Result<()> {
        let peer = self
            .peers
            .get_mut(&peer_id)
            .ok_or_else(|| anyhow!("unknown peer {peer_id:?}"))?;
        peer.enable_encryption(encryption);
        Ok(())
    }

    #[inline]
    fn net_time_f32(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.start_time).as_secs_f32()
    }

    fn default_mtu_for(&self, addr: SocketAddr) -> usize {
        match addr {
            SocketAddr::V4(_) => self.config.default_ipv4_mtu,
            SocketAddr::V6(_) => self.config.default_ipv6_mtu,
        }
    }

    /// Send an application payload (`payload_bits` exact bit length) to `peer_id`
    /// and immediately flush its outgoing UDP datagrams.
    pub fn send(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
    ) -> Result<()> {
        self.send_at(peer_id, method, channel, payload, payload_bits, Instant::now())
    }

    /// Convenience wrapper around [`Self::send`] for byte-aligned payloads.
    pub fn send_bytes(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
    ) -> Result<()> {
        self.send(peer_id, method, channel, payload, payload.len() * 8)
    }

    /// Send an application payload using an explicit timestamp `now` (useful for deterministic tests).
    pub fn send_at(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
        now: Instant,
    ) -> Result<()> {
        let peer = self
            .peers
            .get_mut(&peer_id)
            .ok_or_else(|| anyhow!("unknown peer {peer_id:?}"))?;
        if peer.state != PeerState::Connected {
            bail!("cannot send Data to peer {peer_id:?} before ConnectionEstablished");
        }
        peer.queue_application_message(method, channel, payload, payload_bits, now)?;
        Self::flush_peer(&self.socket, peer);
        Ok(())
    }

    /// Send a `Disconnect(reason)` control frame to `peer_id` and remove the peer.
    pub fn disconnect(&mut self, peer_id: PeerId, reason: &str) -> Result<()> {
        let Some(mut peer) = self.peers.remove(&peer_id) else {
            bail!("unknown peer {peer_id:?}");
        };
        self.addr_to_peer.remove(&peer.addr);
        let frame = encode_disconnect_frame(reason)?;
        peer.outgoing_frames.push(frame);
        Self::flush_peer(&self.socket, &mut peer);
        Ok(())
    }

    /// Poll the UDP socket, advance timers (retransmits, keepalive pings, idle timeouts,
    /// fragment TTLs), flush outgoing datagrams, and return all resulting [`LidgrenEvent`]s.
    pub fn poll(&mut self, now: Instant) -> Vec<LidgrenEvent> {
        let mut events = Vec::new();

        // 1. Drain all available UDP datagrams without blocking.
        loop {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, addr)) => {
                    let datagram = self.recv_buf[..len].to_vec();
                    self.handle_datagram(addr, &datagram, now, &mut events);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // 2. Drive per-peer timers (timeouts, keepalive pings, retransmits, fragment expiry).
        let mut timed_out: Vec<(PeerId, String, bool)> = Vec::new();
        for peer in self.peers.values_mut() {
            peer.reassembler.evict_expired(now);

            match peer.state {
                PeerState::RespondedConnect => {
                    if now.saturating_duration_since(peer.created_at)
                        >= self.config.handshake_timeout
                    {
                        timed_out.push((peer.id, "Handshake timed out".to_string(), false));
                        continue;
                    }
                }
                PeerState::Connected => {
                    if now.saturating_duration_since(peer.last_heard)
                        >= self.config.connection_timeout
                    {
                        timed_out.push((peer.id, "Connection timed out".to_string(), true));
                        continue;
                    }
                    if now.saturating_duration_since(peer.last_ping_sent)
                        >= self.config.ping_interval
                    {
                        let num = peer.next_ping_number;
                        peer.next_ping_number = peer.next_ping_number.wrapping_add(1);
                        peer.last_ping_sent = now;
                        peer.pending_ping = Some((num, now));
                        peer.outgoing_frames.push(LidgrenFrame {
                            msg_type: NetMessageType::Ping,
                            is_fragment: false,
                            seq: 0,
                            payload_bit_len: 8,
                            payload: vec![num],
                        });
                    }
                    peer.collect_all_retransmits(now);
                }
            }

            peer.drain_acks_into_outgoing();
            Self::flush_peer(&self.socket, peer);
        }

        // 3. Remove timed-out peers and emit Disconnected for established peers.
        for (peer_id, reason, was_connected) in timed_out {
            if let Some(peer) = self.peers.remove(&peer_id) {
                self.addr_to_peer.remove(&peer.addr);
                if was_connected {
                    events.push(LidgrenEvent::Disconnected { peer_id, reason });
                }
            }
        }

        events
    }

    fn handle_datagram(
        &mut self,
        addr: SocketAddr,
        datagram: &[u8],
        now: Instant,
        events: &mut Vec<LidgrenEvent>,
    ) {
        let Ok(frames) = decode_datagram(datagram) else {
            return;
        };

        for frame in frames {
            match frame.msg_type {
                NetMessageType::Connect => {
                    self.handle_connect(addr, &frame, now, events);
                }
                NetMessageType::ConnectionEstablished => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            if peer.state == PeerState::RespondedConnect {
                                peer.state = PeerState::Connected;
                                events.push(LidgrenEvent::Connected {
                                    peer_id: peer.id,
                                    addr: peer.addr,
                                    remote_uid: peer.remote_uid,
                                    hail: peer.hail.clone(),
                                });
                            }
                        }
                    }
                }
                NetMessageType::Ping => {
                    let net_time = self.net_time_f32(now);
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            if frame.payload_bit_len >= 8 && !frame.payload.is_empty() {
                                let ping_num = frame.payload[0];
                                let pong = encode_pong_frame(ping_num, net_time);
                                peer.outgoing_frames.push(pong);
                            }
                        }
                    }
                }
                NetMessageType::Pong => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            if frame.payload_bit_len >= 8 && !frame.payload.is_empty() {
                                let ping_num = frame.payload[0];
                                if let Some((expected_num, sent_at)) = peer.pending_ping {
                                    if expected_num == ping_num {
                                        peer.pending_ping = None;
                                        peer.update_rtt(now.saturating_duration_since(sent_at));
                                    }
                                }
                            }
                        }
                    }
                }
                NetMessageType::Acknowledge => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            peer.handle_ack_frame(&frame, now);
                        }
                    }
                }
                NetMessageType::Disconnect => {
                    if let Some(peer_id) = self.addr_to_peer.remove(&addr) {
                        if let Some(peer) = self.peers.remove(&peer_id) {
                            let reason = decode_disconnect_reason(&frame);
                            if peer.state == PeerState::Connected {
                                events.push(LidgrenEvent::Disconnected { peer_id, reason });
                            }
                        }
                    }
                }
                NetMessageType::ExpandMtuRequest => {
                    let default_mtu = self.default_mtu_for(addr);
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            let proposed = (frame.payload.len() + FRAME_HEADER_BYTES)
                                .clamp(default_mtu, DEFAULT_IPV6_MTU);
                            if proposed > peer.mtu {
                                peer.mtu = proposed;
                            }
                            let mut w = BitWriter::with_capacity_bytes(2);
                            w.write_u16(peer.mtu as u16);
                            peer.outgoing_frames.push(LidgrenFrame {
                                msg_type: NetMessageType::ExpandMtuSuccess,
                                is_fragment: false,
                                seq: 0,
                                payload_bit_len: 16,
                                payload: w.into_bytes(),
                            });
                        }
                    }
                }
                mt if mt.is_user_data() => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            if peer.state == PeerState::Connected {
                                peer.handle_user_frame(frame, now, events);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn handle_connect(
        &mut self,
        addr: SocketAddr,
        frame: &LidgrenFrame,
        now: Instant,
        events: &mut Vec<LidgrenEvent>,
    ) {
        let Ok(mut reader) = BitReader::with_bit_len(&frame.payload, frame.payload_bit_len as usize)
        else {
            return;
        };
        let Ok(app_id) = reader.read_string() else {
            return;
        };
        if app_id != self.config.app_id {
            return;
        }
        let Ok(client_uid) = reader.read_i64() else {
            return;
        };
        let Ok(_client_time) = reader.read_f32() else {
            return;
        };
        let rem_bytes = reader.remaining_bits() / 8;
        let hail = reader.read_bytes(rem_bytes).unwrap_or_default();

        let resp_frame = encode_connect_response_frame(
            &self.config.app_id,
            self.config.server_uid,
            self.net_time_f32(now),
            &[],
        );

        if let Some(&existing_id) = self.addr_to_peer.get(&addr) {
            let same_uid = self
                .peers
                .get(&existing_id)
                .is_some_and(|p| p.remote_uid == client_uid);
            if same_uid {
                if let Some(peer) = self.peers.get_mut(&existing_id) {
                    peer.last_heard = now;
                    if let Ok(rf) = resp_frame {
                        peer.outgoing_frames.push(rf);
                    }
                }
                return;
            }
            // Different client UID on same SocketAddr -> replace stale session.
            if let Some(old) = self.peers.remove(&existing_id) {
                self.addr_to_peer.remove(&addr);
                if old.state == PeerState::Connected {
                    events.push(LidgrenEvent::Disconnected {
                        peer_id: existing_id,
                        reason: "Reconnected with new unique identifier".to_string(),
                    });
                }
            }
        }

        if self.peers.len() >= self.config.max_peers {
            return;
        }

        let peer_id = PeerId(self.next_peer_id);
        self.next_peer_id += 1;
        let mtu = self.default_mtu_for(addr);
        let mut peer = LidgrenPeer::new(peer_id, addr, client_uid, hail, mtu, now);
        if let Ok(rf) = resp_frame {
            peer.outgoing_frames.push(rf);
        }
        self.addr_to_peer.insert(addr, peer_id);
        self.peers.insert(peer_id, peer);
    }

    fn flush_peer(socket: &UdpSocket, peer: &mut LidgrenPeer) {
        if peer.outgoing_frames.is_empty() {
            return;
        }
        let frames = std::mem::take(&mut peer.outgoing_frames);
        if let Ok(datagrams) = encode_datagrams(&frames, peer.mtu) {
            for dgram in datagrams {
                let _ = socket.send_to(&dgram, peer.addr);
            }
        }
    }
}

/// Encode a Lidgren `Connect` frame payload (`app_id`, `uid`, `net_time`, optional `hail`).
pub fn encode_connect_frame(
    app_id: &str,
    client_uid: i64,
    client_time: f32,
    hail: &[u8],
) -> Result<LidgrenFrame> {
    let mut w = BitWriter::new();
    w.write_string(app_id);
    w.write_i64(client_uid);
    w.write_f32(client_time);
    w.write_bytes(hail);
    let bit_len = u16::try_from(w.bit_len())
        .map_err(|_| anyhow!("Connect frame exceeds 16-bit bit length"))?;
    LidgrenFrame::new(NetMessageType::Connect, false, 0, bit_len, w.into_bytes())
}

/// Encode a Lidgren `ConnectResponse` frame (`app_id`, `server_uid`, `server_time`, optional `hail`).
pub fn encode_connect_response_frame(
    app_id: &str,
    server_uid: i64,
    server_time: f32,
    hail: &[u8],
) -> Result<LidgrenFrame> {
    let mut w = BitWriter::new();
    w.write_string(app_id);
    w.write_i64(server_uid);
    w.write_f32(server_time);
    w.write_bytes(hail);
    let bit_len = u16::try_from(w.bit_len())
        .map_err(|_| anyhow!("ConnectResponse frame exceeds 16-bit bit length"))?;
    LidgrenFrame::new(
        NetMessageType::ConnectResponse,
        false,
        0,
        bit_len,
        w.into_bytes(),
    )
}

/// Encode a Lidgren `ConnectionEstablished` frame (`net_time: f32`).
pub fn encode_connection_established_frame(net_time: f32) -> LidgrenFrame {
    let mut w = BitWriter::with_capacity_bytes(4);
    w.write_f32(net_time);
    LidgrenFrame {
        msg_type: NetMessageType::ConnectionEstablished,
        is_fragment: false,
        seq: 0,
        payload_bit_len: 32,
        payload: w.into_bytes(),
    }
}

/// Encode a Lidgren `Pong` frame (`ping_number: u8`, `server_net_time: f32`).
pub fn encode_pong_frame(ping_number: u8, server_net_time: f32) -> LidgrenFrame {
    let mut w = BitWriter::with_capacity_bytes(5);
    w.write_u8(ping_number);
    w.write_f32(server_net_time);
    LidgrenFrame {
        msg_type: NetMessageType::Pong,
        is_fragment: false,
        seq: 0,
        payload_bit_len: 40,
        payload: w.into_bytes(),
    }
}

/// Encode a Lidgren `Disconnect(reason)` frame.
pub fn encode_disconnect_frame(reason: &str) -> Result<LidgrenFrame> {
    let mut w = BitWriter::new();
    w.write_string(reason);
    let bit_len = u16::try_from(w.bit_len())
        .map_err(|_| anyhow!("Disconnect reason exceeds 16-bit bit length"))?;
    LidgrenFrame::new(NetMessageType::Disconnect, false, 0, bit_len, w.into_bytes())
}

fn decode_disconnect_reason(frame: &LidgrenFrame) -> String {
    if frame.payload_bit_len == 0 {
        return String::new();
    }
    BitReader::with_bit_len(&frame.payload, frame.payload_bit_len as usize)
        .and_then(|mut r| r.read_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recv_frames(sock: &UdpSocket) -> Vec<LidgrenFrame> {
        let mut buf = [0u8; 65_536];
        let (len, _) = sock.recv_from(&mut buf).expect("recv_from datagram");
        decode_datagram(&buf[..len]).expect("decode_datagram")
    }

    #[test]
    fn loopback_udp_full_lifecycle_handshake_ping_ordered_retransmit_encrypted_disconnect() {
        let cfg = LidgrenConfig {
            ping_interval: Duration::from_secs(60), // avoid unsolicited pings during deterministic steps
            ..Default::default()
        };
        let mut server = LidgrenServer::bind("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
        let srv_addr = server.local_addr().unwrap();

        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let mut now = Instant::now();

        // 1. Connect -> ConnectResponse
        let connect = encode_connect_frame("RobustToolbox", 0x1122_3344_5566_7788, 1.25, b"hail!")
            .unwrap();
        client.send_to(&connect.encode().unwrap(), srv_addr).unwrap();

        let events = server.poll(now);
        assert!(events.is_empty()); // not yet ConnectionEstablished

        let resp_frames = recv_frames(&client);
        assert_eq!(resp_frames.len(), 1);
        assert_eq!(resp_frames[0].msg_type, NetMessageType::ConnectResponse);
        {
            let mut r = BitReader::with_bit_len(
                &resp_frames[0].payload,
                resp_frames[0].payload_bit_len as usize,
            )
            .unwrap();
            assert_eq!(r.read_string().unwrap(), "RobustToolbox");
            let _server_uid = r.read_i64().unwrap();
            let _server_time = r.read_f32().unwrap();
        }

        // 2. ConnectionEstablished -> Connected event
        let est = encode_connection_established_frame(1.30);
        client.send_to(&est.encode().unwrap(), srv_addr).unwrap();
        let events = server.poll(now);
        assert_eq!(events.len(), 1);
        let peer_id = match &events[0] {
            LidgrenEvent::Connected {
                peer_id,
                remote_uid,
                hail,
                ..
            } => {
                assert_eq!(*remote_uid, 0x1122_3344_5566_7788);
                assert_eq!(hail, b"hail!");
                *peer_id
            }
            other => panic!("expected Connected, got {other:?}"),
        };

        // 3. Ping -> immediate Pong
        let ping = LidgrenFrame {
            msg_type: NetMessageType::Ping,
            is_fragment: false,
            seq: 0,
            payload_bit_len: 8,
            payload: vec![42],
        };
        client.send_to(&ping.encode().unwrap(), srv_addr).unwrap();
        assert!(server.poll(now).is_empty());
        let pong_frames = recv_frames(&client);
        assert_eq!(pong_frames.len(), 1);
        assert_eq!(pong_frames[0].msg_type, NetMessageType::Pong);
        assert_eq!(pong_frames[0].payload_bit_len, 40);
        assert_eq!(pong_frames[0].payload[0], 42);

        // 4. Client -> Server ReliableOrdered out-of-order delivery (seq 1 then seq 0)
        let f_seq1 =
            LidgrenFrame::from_bytes(NetMessageType::UserReliableOrdered(2), 1, b"second".to_vec())
                .unwrap();
        let f_seq0 =
            LidgrenFrame::from_bytes(NetMessageType::UserReliableOrdered(2), 0, b"first".to_vec())
                .unwrap();

        // Send seq 1 first -> buffered, ACKed, nothing delivered yet
        client.send_to(&f_seq1.encode().unwrap(), srv_addr).unwrap();
        assert!(server.poll(now).is_empty());
        let ack1 = recv_frames(&client);
        assert_eq!(ack1[0].msg_type, NetMessageType::Acknowledge);
        assert_eq!(ack1[0].payload_bit_len, 24);
        assert_eq!(ack1[0].payload[0], NetMessageType::UserReliableOrdered(2).to_u8());
        assert_eq!(u16::from_le_bytes([ack1[0].payload[1], ack1[0].payload[2]]), 1);

        // Now send seq 0 -> both "first" and "second" delivered in order!
        client.send_to(&f_seq0.encode().unwrap(), srv_addr).unwrap();
        let events = server.poll(now);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            LidgrenEvent::Data {
                peer_id,
                method: NetDeliveryMethod::ReliableOrdered,
                channel: 2,
                payload: b"first".to_vec(),
                bit_len: 40,
            }
        );
        assert_eq!(
            events[1],
            LidgrenEvent::Data {
                peer_id,
                method: NetDeliveryMethod::ReliableOrdered,
                channel: 2,
                payload: b"second".to_vec(),
                bit_len: 48,
            }
        );
        let _ack0 = recv_frames(&client);

        // 5. Server -> Client ReliableOrdered retransmit on dropped packet + ACK stops retransmit
        server
            .send_at(
                peer_id,
                NetDeliveryMethod::ReliableOrdered,
                0,
                b"server-msg",
                b"server-msg".len() * 8,
                now,
            )
            .unwrap();
        let initial = recv_frames(&client);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].msg_type, NetMessageType::UserReliableOrdered(0));
        assert_eq!(initial[0].seq, 0);
        assert_eq!(initial[0].payload, b"server-msg");

        // Simulate packet loss (client doesn't ACK) and advance clock past resend timer
        now += Duration::from_millis(200);
        assert!(server.poll(now).is_empty());
        let retrans = recv_frames(&client);
        assert_eq!(retrans.len(), 1);
        assert_eq!(retrans[0].seq, 0);
        assert_eq!(retrans[0].payload, b"server-msg");

        // Client now sends ACK for (UserReliableOrdered(0), seq=0)
        let ack_frame = LidgrenFrame {
            msg_type: NetMessageType::Acknowledge,
            is_fragment: false,
            seq: 0,
            payload_bit_len: 24,
            payload: vec![NetMessageType::UserReliableOrdered(0).to_u8(), 0, 0],
        };
        client
            .send_to(&ack_frame.encode().unwrap(), srv_addr)
            .unwrap();
        assert!(server.poll(now).is_empty());

        // Advance clock again -> no further retransmits!
        now += Duration::from_millis(300);
        assert!(server.poll(now).is_empty());
        client
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        let mut tmp = [0u8; 64];
        assert!(client.recv_from(&mut tmp).is_err());
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        // 6. Enable per-peer AEAD encryption -> encrypted Data exchange while Ping stays plaintext
        let secret = [0x99u8; 32];
        let mut client_enc = NetEncryption::new_client(&secret);
        server
            .enable_encryption(peer_id, NetEncryption::new_server(&secret))
            .unwrap();
        assert!(server.peer(peer_id).unwrap().is_encrypted());

        // Server -> Client encrypted Data
        server
            .send_at(
                peer_id,
                NetDeliveryMethod::ReliableOrdered,
                0,
                b"secret from server",
                b"secret from server".len() * 8,
                now,
            )
            .unwrap();
        let enc_srv_frames = recv_frames(&client);
        assert_eq!(enc_srv_frames.len(), 1);
        assert_ne!(enc_srv_frames[0].payload, b"secret from server");
        let dec = client_enc.decrypt(&enc_srv_frames[0].payload).unwrap();
        assert_eq!(dec, b"secret from server");

        // ACK seq 1 so server stops retransmitting
        let ack1_srv = LidgrenFrame {
            msg_type: NetMessageType::Acknowledge,
            is_fragment: false,
            seq: 0,
            payload_bit_len: 24,
            payload: vec![NetMessageType::UserReliableOrdered(0).to_u8(), 1, 0],
        };
        client
            .send_to(&ack1_srv.encode().unwrap(), srv_addr)
            .unwrap();

        // Client -> Server encrypted Data
        let enc_cli_payload = client_enc.encrypt(b"secret from client").unwrap();
        let enc_cli_frame = LidgrenFrame::from_bytes(
            NetMessageType::UserReliableUnordered,
            0,
            enc_cli_payload,
        )
        .unwrap();
        client
            .send_to(&enc_cli_frame.encode().unwrap(), srv_addr)
            .unwrap();

        let events = server.poll(now);
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0],
            LidgrenEvent::Data {
                peer_id,
                method: NetDeliveryMethod::ReliableUnordered,
                channel: 0,
                payload: b"secret from client".to_vec(),
                bit_len: b"secret from client".len() * 8,
            }
        );
        let _ack_ru = recv_frames(&client);

        // Library control Ping still works unencrypted after encryption is enabled!
        let ping2 = LidgrenFrame {
            msg_type: NetMessageType::Ping,
            is_fragment: false,
            seq: 0,
            payload_bit_len: 8,
            payload: vec![77],
        };
        client.send_to(&ping2.encode().unwrap(), srv_addr).unwrap();
        assert!(server.poll(now).is_empty());
        let pong2 = recv_frames(&client);
        assert_eq!(pong2[0].msg_type, NetMessageType::Pong);
        assert_eq!(pong2[0].payload[0], 77);

        // 7. Disconnect -> Disconnected event
        let disc = encode_disconnect_frame("Client quitting").unwrap();
        client.send_to(&disc.encode().unwrap(), srv_addr).unwrap();
        let events = server.poll(now);
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0],
            LidgrenEvent::Disconnected {
                peer_id,
                reason: "Client quitting".to_string(),
            }
        );
        assert_eq!(server.peer_count(), 0);
    }

    #[test]
    fn loopback_udp_idle_timeout_emits_disconnected() {
        let cfg = LidgrenConfig {
            connection_timeout: Duration::from_secs(5),
            ping_interval: Duration::from_secs(10),
            ..Default::default()
        };
        let mut server = LidgrenServer::bind("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
        let srv_addr = server.local_addr().unwrap();

        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        let t0 = Instant::now();
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 99, 0.0, &[])
                    .unwrap()
                    .encode()
                    .unwrap(),
                srv_addr,
            )
            .unwrap();
        server.poll(t0);
        client
            .send_to(
                &encode_connection_established_frame(0.1).encode().unwrap(),
                srv_addr,
            )
            .unwrap();
        let events = server.poll(t0);
        assert!(matches!(events.as_slice(), [LidgrenEvent::Connected { .. }]));

        // Advance past connection_timeout without any packets from client
        let events = server.poll(t0 + Duration::from_secs(6));
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            LidgrenEvent::Disconnected { reason, .. } if reason.contains("timed out")
        ));
        assert_eq!(server.peer_count(), 0);
    }

    #[test]
    fn loopback_udp_100kb_encrypted_fragmented_reliable_ordered_across_window() {
        let cfg = LidgrenConfig {
            ping_interval: Duration::from_secs(60),
            ..Default::default()
        };
        let mut server = LidgrenServer::bind("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
        let srv_addr = server.local_addr().unwrap();

        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let now = Instant::now();
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 777, 0.0, &[])
                    .unwrap()
                    .encode()
                    .unwrap(),
                srv_addr,
            )
            .unwrap();
        server.poll(now);
        let _ = recv_frames(&client);
        client
            .send_to(
                &encode_connection_established_frame(0.01).encode().unwrap(),
                srv_addr,
            )
            .unwrap();
        let events = server.poll(now);
        let peer_id = match events[0] {
            LidgrenEvent::Connected { peer_id, .. } => peer_id,
            _ => panic!("expected Connected"),
        };

        let secret = [0x55u8; 32];
        let mut client_enc = NetEncryption::new_client(&secret);
        server
            .enable_encryption(peer_id, NetEncryption::new_server(&secret))
            .unwrap();

        // 100 KB payload exceeds 64-slot reliable send window (~150 fragments at 700B MTU)
        let mut big_payload = vec![0u8; 100 * 1024];
        for (i, b) in big_payload.iter_mut().enumerate() {
            *b = ((i * 73 + 11) & 0xFF) as u8;
        }
        server
            .send_at(
                peer_id,
                NetDeliveryMethod::ReliableOrdered,
                0,
                &big_payload,
                big_payload.len() * 8,
                now,
            )
            .unwrap();

        let mut reassembler = FragmentReassembler::default();
        let mut assembled = None;
        let mut received_frags = 0usize;

        while assembled.is_none() {
            let frames = recv_frames(&client);
            let mut ack_payload = Vec::new();
            for frame in frames {
                assert_eq!(frame.msg_type, NetMessageType::UserReliableOrdered(0));
                assert!(frame.is_fragment);
                received_frags += 1;
                ack_payload.push(frame.msg_type.to_u8());
                ack_payload.extend_from_slice(&frame.seq.to_le_bytes());

                if let Some(msg) = reassembler
                    .insert(&frame.payload, frame.payload_bit_len, now)
                    .unwrap()
                {
                    assembled = Some(msg);
                }
            }

            let ack = LidgrenFrame {
                msg_type: NetMessageType::Acknowledge,
                is_fragment: false,
                seq: 0,
                payload_bit_len: (ack_payload.len() * 8) as u16,
                payload: ack_payload,
            };
            client.send_to(&ack.encode().unwrap(), srv_addr).unwrap();
            server.poll(now);
        }

        assert!(received_frags > RELIABLE_WINDOW_SIZE);
        let encrypted_blob = assembled.unwrap().payload;
        let decrypted = client_enc.decrypt(&encrypted_blob).unwrap();
        assert_eq!(decrypted, big_payload);
    }

    #[test]
    fn unreliable_and_sequenced_frames_emit_acknowledge() {
        let cfg = LidgrenConfig {
            ping_interval: Duration::from_secs(60),
            ..Default::default()
        };
        let mut server = LidgrenServer::bind("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
        let srv_addr = server.local_addr().unwrap();

        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let now = Instant::now();
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 4242, 0.0, &[])
                    .unwrap()
                    .encode()
                    .unwrap(),
                srv_addr,
            )
            .unwrap();
        server.poll(now);
        let _ = recv_frames(&client);

        client
            .send_to(
                &encode_connection_established_frame(0.01).encode().unwrap(),
                srv_addr,
            )
            .unwrap();
        let events = server.poll(now);
        let peer_id = match events.as_slice() {
            [LidgrenEvent::Connected { peer_id, .. }] => *peer_id,
            other => panic!("expected Connected, got {other:?}"),
        };

        // 1. UserUnreliable (e.g. MsgStateAck) must deliver Data AND emit Acknowledge
        let unreli =
            LidgrenFrame::from_bytes(NetMessageType::UserUnreliable, 5, b"state-ack".to_vec())
                .unwrap();
        client.send_to(&unreli.encode().unwrap(), srv_addr).unwrap();
        let events = server.poll(now);
        assert_eq!(
            events,
            vec![LidgrenEvent::Data {
                peer_id,
                method: NetDeliveryMethod::Unreliable,
                channel: 0,
                payload: b"state-ack".to_vec(),
                bit_len: b"state-ack".len() * 8,
            }]
        );
        let ack_frames = recv_frames(&client);
        assert_eq!(ack_frames.len(), 1);
        assert_eq!(ack_frames[0].msg_type, NetMessageType::Acknowledge);
        assert_eq!(ack_frames[0].payload_bit_len, 24);
        assert_eq!(
            ack_frames[0].payload[0],
            NetMessageType::UserUnreliable.to_u8()
        );
        assert_eq!(
            u16::from_le_bytes([ack_frames[0].payload[1], ack_frames[0].payload[2]]),
            5
        );

        // 2. UserSequenced must deliver in-order Data AND emit Acknowledge
        let seq10 = LidgrenFrame::from_bytes(
            NetMessageType::UserSequenced(3),
            10,
            b"seq-10".to_vec(),
        )
        .unwrap();
        client.send_to(&seq10.encode().unwrap(), srv_addr).unwrap();
        let events = server.poll(now);
        assert_eq!(
            events,
            vec![LidgrenEvent::Data {
                peer_id,
                method: NetDeliveryMethod::UnreliableSequenced,
                channel: 3,
                payload: b"seq-10".to_vec(),
                bit_len: b"seq-10".len() * 8,
            }]
        );
        let ack_frames = recv_frames(&client);
        assert_eq!(ack_frames.len(), 1);
        assert_eq!(ack_frames[0].msg_type, NetMessageType::Acknowledge);
        assert_eq!(ack_frames[0].payload_bit_len, 24);
        assert_eq!(
            ack_frames[0].payload[0],
            NetMessageType::UserSequenced(3).to_u8()
        );
        assert_eq!(
            u16::from_le_bytes([ack_frames[0].payload[1], ack_frames[0].payload[2]]),
            10
        );

        // 3. Late/out-of-order UserSequenced is dropped (no Data) but MUST still emit Acknowledge
        let seq9_late = LidgrenFrame::from_bytes(
            NetMessageType::UserSequenced(3),
            9,
            b"seq-9-late".to_vec(),
        )
        .unwrap();
        client
            .send_to(&seq9_late.encode().unwrap(), srv_addr)
            .unwrap();
        let events = server.poll(now);
        assert!(events.is_empty(), "late UserSequenced must not be delivered");
        let ack_frames = recv_frames(&client);
        assert_eq!(ack_frames.len(), 1);
        assert_eq!(ack_frames[0].msg_type, NetMessageType::Acknowledge);
        assert_eq!(ack_frames[0].payload_bit_len, 24);
        assert_eq!(
            ack_frames[0].payload[0],
            NetMessageType::UserSequenced(3).to_u8()
        );
        assert_eq!(
            u16::from_le_bytes([ack_frames[0].payload[1], ack_frames[0].payload[2]]),
            9
        );
    }
}
