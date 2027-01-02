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
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use crypto_box::aead::rand_core::RngCore;
use crypto_box::aead::OsRng;

use crate::bitbuf::{BitReader, BitWriter};
use crate::crypto::{DecryptErrorKind, NetEncryption};

use super::fragment::{
    fragment_payload, needs_fragmentation, next_fragment_group_id, FragmentReassembler,
    DEFAULT_IPV4_MTU, DEFAULT_IPV6_MTU, DEFAULT_MAX_SERVER_PENDING_FRAGMENT_BYTES,
};
use super::packet::{
    encode_frame_parts_into, for_each_datagram_frame, relative_sequence_number, LidgrenFrame,
    LidgrenFrameRef, NetDeliveryMethod, NetMessageType, FRAME_HEADER_BYTES, NUM_CHANNELS,
    NUM_SEQUENCE_NUMBERS,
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

/// Default cap on simultaneous half-open `RespondedConnect` handshakes.
const DEFAULT_MAX_PENDING_HANDSHAKES: usize = 64;

/// Default cap on simultaneous peers from a single non-loopback IP address.
const DEFAULT_MAX_PEERS_PER_IP: usize = 16;

/// Default cap on queued outbound reliable frames per peer before disconnecting a stalled reader.
/// Sized to comfortably handle cold-cache SS13/TGStation `browse_rsc` bursts (TGUI bundles, fonts,
/// and large title banners) while still bounding memory against stalled peers.
const DEFAULT_MAX_QUEUED_RELIABLE_FRAMES: usize = 131_072;

/// Default cap on queued outbound reliable payload bytes per peer (64 MiB).
const DEFAULT_MAX_QUEUED_RELIABLE_BYTES: usize = 64 * 1024 * 1024;

/// Maximum datagrams drained in a single [`LidgrenServer::poll`] call.
const MAX_POLL_DATAGRAMS: usize = 1024;

/// Maximum UDP bytes drained in a single [`LidgrenServer::poll`] call (4 MiB).
const MAX_POLL_BYTES: usize = 4 * 1024 * 1024;

/// Number of higher-sequence ACKs past an unacked frame before triggering immediate fast-retransmit.
const FAST_RETRANSMIT_HOLE_THRESHOLD: u8 = 3;

/// Maximum per-frame retransmit backoff delay for bulk / unordered channels (4 seconds).
const MAX_RETRANSMIT_BACKOFF_SECS: f64 = 4.0;

/// Maximum per-frame retransmit backoff delay on `ReliableOrdered` channel 0 (0.5 seconds)
/// so interactive game state and appearances recover quickly from packet loss.
const MAX_CH0_RETRANSMIT_BACKOFF_SECS: f64 = 0.5;

/// Maximum control / channel-0 datagrams flushed per peer per poll tick.
const MAX_CTRL_DATAGRAMS_PER_FLUSH: usize = 64;

/// Maximum bulk (channel >= 1 / `ReliableUnordered`) datagrams flushed per peer per poll tick.
const MAX_BULK_DATAGRAMS_PER_FLUSH: usize = 24;

/// Maximum bulk payload bytes flushed per peer per poll tick (30 KiB) so large media/browse
/// bursts cannot overflow client `SO_RCVBUF` or starve channel-0 game state.
const MAX_BULK_BYTES_PER_FLUSH: usize = 30 * 1024;

/// Window during which a spoofed `Connect` with a different UID cannot hijack an active `Connected` peer.
const ACTIVE_PEER_CONNECT_PROTECT: Duration = Duration::from_secs(5);

/// Best-effort raise of UDP `SO_SNDBUF` and `SO_RCVBUF` to 4 MiB (fallback 1 MiB) using zero-dep FFI.
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
fn tune_udp_socket_buffers(socket: &UdpSocket) {
    use std::ffi::{c_int, c_void};
    use std::os::unix::io::AsRawFd;

    #[cfg(target_os = "linux")]
    const SOL_SOCKET: c_int = 1;
    #[cfg(target_os = "linux")]
    const SO_SNDBUF: c_int = 7;
    #[cfg(target_os = "linux")]
    const SO_RCVBUF: c_int = 8;

    #[cfg(not(target_os = "linux"))]
    const SOL_SOCKET: c_int = 0xffff;
    #[cfg(not(target_os = "linux"))]
    const SO_SNDBUF: c_int = 0x1001;
    #[cfg(not(target_os = "linux"))]
    const SO_RCVBUF: c_int = 0x1002;

    extern "C" {
        fn setsockopt(
            socket: c_int,
            level: c_int,
            name: c_int,
            value: *const c_void,
            option_len: u32,
        ) -> c_int;
    }

    let fd = socket.as_raw_fd();
    let targets: [c_int; 2] = [4 * 1024 * 1024, 1024 * 1024];
    for opt in [SO_SNDBUF, SO_RCVBUF] {
        for target in targets {
            // SAFETY: `fd` is a valid open UDP socket descriptor owned by `socket`, and
            // `&target` points to an initialized `c_int` of length `size_of::<c_int>()`.
            let rc = unsafe {
                setsockopt(
                    fd,
                    SOL_SOCKET,
                    opt,
                    std::ptr::from_ref(&target).cast::<c_void>(),
                    std::mem::size_of::<c_int>() as u32,
                )
            };
            if rc == 0 {
                break;
            }
        }
    }
}

/// Best-effort raise of UDP `SO_SNDBUF` and `SO_RCVBUF` to 4 MiB (fallback 1 MiB) on Windows.
#[cfg(windows)]
fn tune_udp_socket_buffers(socket: &UdpSocket) {
    use std::ffi::c_int;
    use std::os::windows::io::AsRawSocket;

    const SOL_SOCKET: c_int = 0xffff;
    const SO_SNDBUF: c_int = 0x1001;
    const SO_RCVBUF: c_int = 0x1002;

    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(
            s: usize,
            level: c_int,
            optname: c_int,
            optval: *const u8,
            optlen: c_int,
        ) -> c_int;
    }

    let raw = socket.as_raw_socket() as usize;
    let targets: [c_int; 2] = [4 * 1024 * 1024, 1024 * 1024];
    for opt in [SO_SNDBUF, SO_RCVBUF] {
        for target in targets {
            // SAFETY: `raw` is a valid open Winsock UDP socket handle owned by `socket`, and
            // `&target` points to an initialized `c_int` of length `size_of::<c_int>()`.
            let rc = unsafe {
                setsockopt(
                    raw,
                    SOL_SOCKET,
                    opt,
                    std::ptr::from_ref(&target).cast::<u8>(),
                    std::mem::size_of::<c_int>() as c_int,
                )
            };
            if rc == 0 {
                break;
            }
        }
    }
}

#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
fn tune_udp_socket_buffers(_socket: &UdpSocket) {}

/// Returns true for control frames and channel-0 gameplay traffic prioritized ahead of bulk transfers.
#[inline]
fn is_ctrl_priority(msg_type: NetMessageType) -> bool {
    !matches!(
        msg_type,
        NetMessageType::UserReliableUnordered
            | NetMessageType::UserReliableOrdered(1..)
            | NetMessageType::UserReliableSequenced(1..)
    )
}

/// Returns true when a UDP `send_to` error indicates transient kernel buffer backpressure
/// (`WouldBlock` or OS `ENOBUFS` / `WSAENOBUFS`) and frames must be retained for retry.
#[inline]
fn is_transient_send_backpressure(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::WouldBlock {
        return true;
    }
    #[cfg(target_os = "linux")]
    if err.raw_os_error() == Some(105) {
        return true;
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    if err.raw_os_error() == Some(55) {
        return true;
    }
    #[cfg(windows)]
    if err.raw_os_error() == Some(10055) {
        return true;
    }
    false
}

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
    pub max_pending_handshakes: usize,
    pub max_peers_per_ip: usize,
    pub max_server_pending_fragment_bytes: usize,
    pub max_queued_reliable_frames: usize,
    pub max_queued_reliable_bytes: usize,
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
            max_pending_handshakes: DEFAULT_MAX_PENDING_HANDSHAKES,
            max_peers_per_ip: DEFAULT_MAX_PEERS_PER_IP,
            max_server_pending_fragment_bytes: DEFAULT_MAX_SERVER_PENDING_FRAGMENT_BYTES,
            max_queued_reliable_frames: DEFAULT_MAX_QUEUED_RELIABLE_FRAMES,
            max_queued_reliable_bytes: DEFAULT_MAX_QUEUED_RELIABLE_BYTES,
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
struct PeerFrame {
    msg_type: NetMessageType,
    is_fragment: bool,
    seq: u16,
    payload_bit_len: u16,
    payload: Arc<[u8]>,
}

impl PeerFrame {
    #[inline]
    fn from_lidgren(frame: LidgrenFrame) -> Self {
        Self {
            msg_type: frame.msg_type,
            is_fragment: frame.is_fragment,
            seq: frame.seq,
            payload_bit_len: frame.payload_bit_len,
            payload: Arc::from(frame.payload),
        }
    }

    #[inline]
    fn encoded_len(&self) -> usize {
        FRAME_HEADER_BYTES + (self.payload_bit_len as usize).div_ceil(8)
    }
}

#[derive(Debug, Clone)]
struct QueuedReliableFrame {
    is_fragment: bool,
    payload_bit_len: u16,
    payload: Arc<[u8]>,
}

#[derive(Debug, Clone)]
struct InFlightFrame {
    frame: PeerFrame,
    sent_at: Instant,
    last_resend: Instant,
    send_count: u32,
    holes_seen: u8,
    acked: bool,
}

#[derive(Debug)]
struct ReliableSender {
    msg_type: NetMessageType,
    window_start: u16,
    next_seq: u16,
    in_flight: Vec<Option<InFlightFrame>>,
    queued: VecDeque<QueuedReliableFrame>,
    queued_bytes: usize,
}

impl ReliableSender {
    fn new(msg_type: NetMessageType) -> Self {
        Self {
            msg_type,
            window_start: 0,
            next_seq: 0,
            in_flight: vec![None; RELIABLE_WINDOW_SIZE],
            queued: VecDeque::new(),
            queued_bytes: 0,
        }
    }

    #[inline]
    fn queued_len(&self) -> usize {
        self.queued.len()
    }

    #[inline]
    fn queued_bytes(&self) -> usize {
        self.queued_bytes
    }

    #[inline]
    fn in_flight_len(&self) -> usize {
        usize::try_from(relative_sequence_number(self.next_seq, self.window_start)).unwrap_or(0)
    }

    #[inline]
    fn has_in_flight(&self) -> bool {
        self.window_start != self.next_seq
    }

    fn enqueue(
        &mut self,
        frame: QueuedReliableFrame,
        now: Instant,
        out: &mut VecDeque<PeerFrame>,
    ) {
        self.queued_bytes = self.queued_bytes.saturating_add(frame.payload.len());
        self.queued.push_back(frame);
        self.pump_window(now, out);
    }

    /// Push an urgent unordered batch to the front of `self.queued` (preserving internal
    /// fragment order) and place any immediately-pumped frames at the front of `out`.
    fn enqueue_front_batch(
        &mut self,
        frames: impl DoubleEndedIterator<Item = QueuedReliableFrame>,
        now: Instant,
        out: &mut VecDeque<PeerFrame>,
    ) {
        for frame in frames.rev() {
            self.queued_bytes = self.queued_bytes.saturating_add(frame.payload.len());
            self.queued.push_front(frame);
        }
        let mut pumped = VecDeque::new();
        self.pump_window(now, &mut pumped);
        while let Some(pf) = pumped.pop_back() {
            out.push_front(pf);
        }
    }

    fn pump_window(&mut self, now: Instant, out: &mut VecDeque<PeerFrame>) {
        while (relative_sequence_number(self.next_seq, self.window_start) as usize)
            < RELIABLE_WINDOW_SIZE
        {
            let Some(q) = self.queued.pop_front() else {
                break;
            };
            self.queued_bytes = self.queued_bytes.saturating_sub(q.payload.len());
            let seq = self.next_seq;
            self.next_seq = (self.next_seq + 1) % NUM_SEQUENCE_NUMBERS;
            let frame = PeerFrame {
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
                holes_seen: 0,
                acked: false,
            });
            out.push_back(frame);
        }
    }

    /// Mark `seq` as acknowledged. Returns an RTT sample if this packet was never retransmitted,
    /// and triggers hole-in-sequence fast-retransmit for earlier unacked frames.
    fn on_ack(&mut self, seq: u16, now: Instant, out: &mut VecDeque<PeerFrame>) -> Option<Duration> {
        let rel = relative_sequence_number(seq, self.window_start);
        if rel < 0 || (rel as usize) >= RELIABLE_WINDOW_SIZE {
            return None;
        }
        let slot = (seq as usize) % RELIABLE_WINDOW_SIZE;
        let mut rtt_sample = None;
        let mut newly_acked = false;
        if let Some(entry) = self.in_flight[slot].as_mut() {
            if entry.frame.seq == seq && !entry.acked {
                entry.acked = true;
                newly_acked = true;
                if entry.send_count == 1 {
                    rtt_sample = Some(now.saturating_duration_since(entry.sent_at));
                }
            }
        }

        // Hole-in-sequence fast-retransmit: when higher-sequence frames are ACKed ahead of
        // an unacked frame, fast-retransmit once FAST_RETRANSMIT_HOLE_THRESHOLD holes accumulate.
        if newly_acked && rel > 0 {
            let mut s = self.window_start;
            while s != seq {
                let hole_slot = (s as usize) % RELIABLE_WINDOW_SIZE;
                if let Some(entry) = self.in_flight[hole_slot].as_mut() {
                    if entry.frame.seq == s && !entry.acked {
                        entry.holes_seen = entry.holes_seen.saturating_add(1);
                        if entry.holes_seen >= FAST_RETRANSMIT_HOLE_THRESHOLD {
                            entry.holes_seen = 0;
                            entry.last_resend = now;
                            entry.send_count = entry.send_count.saturating_add(1);
                            out.push_back(entry.frame.clone());
                        }
                    }
                }
                s = (s + 1) % NUM_SEQUENCE_NUMBERS;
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
        base_resend_delay: Duration,
        tlp_delay: Option<Duration>,
        max_backoff_secs: f64,
        out: &mut VecDeque<PeerFrame>,
    ) {
        if self.window_start == self.next_seq {
            return;
        }
        let base_secs = base_resend_delay.as_secs_f64();
        let mut seq = self.window_start;
        while seq != self.next_seq {
            let slot = (seq as usize) % RELIABLE_WINDOW_SIZE;
            if let Some(entry) = self.in_flight[slot].as_mut() {
                if !entry.acked {
                    let frames_after =
                        relative_sequence_number(self.next_seq, seq).saturating_sub(1);
                    let frame_delay = if entry.send_count == 1
                        && frames_after < i32::from(FAST_RETRANSMIT_HOLE_THRESHOLD)
                    {
                        if let Some(tlp) = tlp_delay {
                            tlp.min(Duration::from_secs_f64(max_backoff_secs))
                        } else {
                            Duration::from_secs_f64(base_secs.min(max_backoff_secs))
                        }
                    } else {
                        let exp = entry.send_count.saturating_sub(1).min(12) as i32;
                        let delay_secs = (base_secs * 1.5_f64.powi(exp)).min(max_backoff_secs);
                        Duration::from_secs_f64(delay_secs)
                    };
                    if now.saturating_duration_since(entry.last_resend) >= frame_delay {
                        entry.last_resend = now;
                        entry.holes_seen = 0;
                        entry.send_count = entry.send_count.saturating_add(1);
                        out.push_back(entry.frame.clone());
                    }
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
    fatal_disconnect: Option<String>,

    // Outgoing channels
    unreliable_send_seq: u16,
    unreliable_seq_send: [u16; NUM_CHANNELS as usize],
    rel_unordered_send: ReliableSender,
    rel_sequenced_send: [Option<Box<ReliableSender>>; NUM_CHANNELS as usize],
    rel_ordered_send: [Option<Box<ReliableSender>>; NUM_CHANNELS as usize],
    active_sequenced_mask: u32,
    active_ordered_mask: u32,

    // Incoming channels
    unreliable_seq_recv: [Option<u16>; NUM_CHANNELS as usize],
    rel_unordered_recv: ReliableUnorderedReceiver,
    rel_sequenced_recv: [u16; NUM_CHANNELS as usize],
    rel_ordered_recv: [Option<Box<ReliableOrderedReceiver>>; NUM_CHANNELS as usize],

    // Pending frames to transmit on next flush (priority-separated)
    pending_acks: Vec<(u8, u16)>,
    outgoing_ctrl_frames: VecDeque<PeerFrame>,
    outgoing_bulk_frames: VecDeque<PeerFrame>,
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
            fatal_disconnect: None,
            unreliable_send_seq: 0,
            unreliable_seq_send: [0; NUM_CHANNELS as usize],
            rel_unordered_send: ReliableSender::new(NetMessageType::UserReliableUnordered),
            rel_sequenced_send: std::array::from_fn(|_| None),
            rel_ordered_send: std::array::from_fn(|_| None),
            active_sequenced_mask: 0,
            active_ordered_mask: 0,
            unreliable_seq_recv: [None; NUM_CHANNELS as usize],
            rel_unordered_recv: ReliableUnorderedReceiver::new(),
            rel_sequenced_recv: [0; NUM_CHANNELS as usize],
            rel_ordered_recv: std::array::from_fn(|_| None),
            pending_acks: Vec::new(),
            outgoing_ctrl_frames: VecDeque::new(),
            outgoing_bulk_frames: VecDeque::new(),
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

    /// Number of `ReliableUnordered` frames currently occupying the active send window.
    #[inline]
    pub fn rel_unordered_in_flight_len(&self) -> usize {
        self.rel_unordered_send.in_flight_len()
    }

    /// Number of `ReliableUnordered` frames waiting behind the send window.
    #[inline]
    pub fn rel_unordered_queued_len(&self) -> usize {
        self.rel_unordered_send.queued_len()
    }

    /// Total `ReliableUnordered` pending frames (in-flight window + queued backlog).
    #[inline]
    pub fn rel_unordered_pending_frames(&self) -> usize {
        self.rel_unordered_send
            .in_flight_len()
            .saturating_add(self.rel_unordered_send.queued_len())
    }

    /// Number of control / channel-0 frames awaiting UDP socket flush.
    #[inline]
    pub fn outgoing_ctrl_len(&self) -> usize {
        self.outgoing_ctrl_frames.len()
    }

    /// Number of bulk frames (channel >= 1 / `ReliableUnordered`) awaiting UDP socket flush.
    #[inline]
    pub fn outgoing_bulk_len(&self) -> usize {
        self.outgoing_bulk_frames.len()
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

    /// Tail-loss probe timeout for unacked tail packets on `ReliableOrdered` channel 0.
    fn ch0_tlp_delay(&self) -> Duration {
        let secs = (2.0 * self.rtt_secs).max(0.050);
        Duration::from_secs_f64(secs)
    }

    fn reliable_sender_mut(&mut self, msg_type: NetMessageType) -> Option<&mut ReliableSender> {
        match msg_type {
            NetMessageType::UserReliableUnordered => Some(&mut self.rel_unordered_send),
            NetMessageType::UserReliableSequenced(ch) => {
                self.active_sequenced_mask |= 1u32 << ch;
                let slot = &mut self.rel_sequenced_send[ch as usize];
                Some(slot.get_or_insert_with(|| Box::new(ReliableSender::new(msg_type))))
            }
            NetMessageType::UserReliableOrdered(ch) => {
                self.active_ordered_mask |= 1u32 << ch;
                let slot = &mut self.rel_ordered_send[ch as usize];
                Some(slot.get_or_insert_with(|| Box::new(ReliableSender::new(msg_type))))
            }
            _ => None,
        }
    }

    fn total_queued_reliable(&self) -> (usize, usize) {
        let mut frames = self.rel_unordered_send.queued_len();
        let mut bytes = self.rel_unordered_send.queued_bytes();
        let mut seq_mask = self.active_sequenced_mask;
        while seq_mask != 0 {
            let ch = seq_mask.trailing_zeros() as usize;
            seq_mask &= seq_mask - 1;
            if let Some(sender) = self.rel_sequenced_send[ch].as_deref() {
                frames = frames.saturating_add(sender.queued_len());
                bytes = bytes.saturating_add(sender.queued_bytes());
            }
        }
        let mut ord_mask = self.active_ordered_mask;
        while ord_mask != 0 {
            let ch = ord_mask.trailing_zeros() as usize;
            ord_mask &= ord_mask - 1;
            if let Some(sender) = self.rel_ordered_send[ch].as_deref() {
                frames = frames.saturating_add(sender.queued_len());
                bytes = bytes.saturating_add(sender.queued_bytes());
            }
        }
        (frames, bytes)
    }

    #[inline]
    fn has_any_in_flight(&self) -> bool {
        if self.rel_unordered_send.has_in_flight() {
            return true;
        }
        let mut seq_mask = self.active_sequenced_mask;
        while seq_mask != 0 {
            let ch = seq_mask.trailing_zeros() as usize;
            seq_mask &= seq_mask - 1;
            if self.rel_sequenced_send[ch]
                .as_deref()
                .is_some_and(ReliableSender::has_in_flight)
            {
                return true;
            }
        }
        let mut ord_mask = self.active_ordered_mask;
        while ord_mask != 0 {
            let ch = ord_mask.trailing_zeros() as usize;
            ord_mask &= ord_mask - 1;
            if self.rel_ordered_send[ch]
                .as_deref()
                .is_some_and(ReliableSender::has_in_flight)
            {
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_application_message(
        &mut self,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
        now: Instant,
        max_queued: (usize, usize),
        urgent_unordered: bool,
    ) -> Result<()> {
        let (max_queued_frames, max_queued_bytes) = max_queued;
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
        let encrypted_storage: Option<Vec<u8>>;
        let (wire_slice, wire_bits): (&[u8], usize) = if let Some(enc) = self.encryption.as_mut() {
            let ct = enc.encrypt(&payload[..required_bytes])?;
            let bits = ct.len() * 8;
            encrypted_storage = Some(ct);
            (encrypted_storage.as_deref().unwrap(), bits)
        } else {
            encrypted_storage = None;
            (&payload[..required_bytes], payload_bits)
        };

        let front_of_queue = urgent_unordered && method == NetDeliveryMethod::ReliableUnordered;
        let is_ctrl = is_ctrl_priority(msg_type);

        // Fast path: unfragmented message (~99% of game traffic) avoids Vec<pieces> allocation
        // and allocates only a single Arc<[u8]> shared between in_flight and outgoing frames.
        if !needs_fragmentation(wire_bits, self.mtu) {
            let bit_len = wire_bits as u16;
            let data: Arc<[u8]> = match encrypted_storage {
                Some(ct) => Arc::from(ct),
                None => Arc::from(wire_slice),
            };
            match method {
                NetDeliveryMethod::Unreliable => {
                    let seq = self.unreliable_send_seq;
                    self.unreliable_send_seq = (seq + 1) % NUM_SEQUENCE_NUMBERS;
                    self.outgoing_ctrl_frames.push_back(PeerFrame {
                        msg_type,
                        is_fragment: false,
                        seq,
                        payload_bit_len: bit_len,
                        payload: data,
                    });
                }
                NetDeliveryMethod::UnreliableSequenced => {
                    let seq = self.unreliable_seq_send[channel as usize];
                    self.unreliable_seq_send[channel as usize] = (seq + 1) % NUM_SEQUENCE_NUMBERS;
                    self.outgoing_ctrl_frames.push_back(PeerFrame {
                        msg_type,
                        is_fragment: false,
                        seq,
                        payload_bit_len: bit_len,
                        payload: data,
                    });
                }
                NetDeliveryMethod::ReliableUnordered
                | NetDeliveryMethod::ReliableSequenced
                | NetDeliveryMethod::ReliableOrdered => {
                    let (cur_frames, cur_bytes) = self.total_queued_reliable();
                    let add_bytes = data.len();
                    if cur_frames.saturating_add(1) > max_queued_frames
                        || cur_bytes.saturating_add(add_bytes) > max_queued_bytes
                    {
                        bail!(
                            "peer {:?} reliable send queue overflow ({} + 1 frames > {} or {} + {} bytes > {})",
                            self.id,
                            cur_frames,
                            max_queued_frames,
                            cur_bytes,
                            add_bytes,
                            max_queued_bytes
                        );
                    }
                    let mut out = if is_ctrl {
                        std::mem::take(&mut self.outgoing_ctrl_frames)
                    } else {
                        std::mem::take(&mut self.outgoing_bulk_frames)
                    };
                    let sender = self
                        .reliable_sender_mut(msg_type)
                        .expect("reliable delivery always maps to a ReliableSender");
                    let qframe = QueuedReliableFrame {
                        is_fragment: false,
                        payload_bit_len: bit_len,
                        payload: data,
                    };
                    if front_of_queue {
                        sender.enqueue_front_batch(std::iter::once(qframe), now, &mut out);
                    } else {
                        sender.enqueue(qframe, now, &mut out);
                    }
                    if is_ctrl {
                        self.outgoing_ctrl_frames = out;
                    } else {
                        self.outgoing_bulk_frames = out;
                    }
                }
            }
            return Ok(());
        }

        // Fragmented path for oversized payloads (> MTU).
        let group_id = next_fragment_group_id(&mut self.next_frag_group_id);
        let frags = fragment_payload(group_id, wire_slice, wire_bits, self.mtu)?;

        match method {
            NetDeliveryMethod::Unreliable => {
                for f in frags {
                    let seq = self.unreliable_send_seq;
                    self.unreliable_send_seq = (seq + 1) % NUM_SEQUENCE_NUMBERS;
                    self.outgoing_ctrl_frames.push_back(PeerFrame {
                        msg_type,
                        is_fragment: true,
                        seq,
                        payload_bit_len: f.payload_bit_len,
                        payload: Arc::from(f.payload),
                    });
                }
            }
            NetDeliveryMethod::UnreliableSequenced => {
                for f in frags {
                    let seq = self.unreliable_seq_send[channel as usize];
                    self.unreliable_seq_send[channel as usize] = (seq + 1) % NUM_SEQUENCE_NUMBERS;
                    self.outgoing_ctrl_frames.push_back(PeerFrame {
                        msg_type,
                        is_fragment: true,
                        seq,
                        payload_bit_len: f.payload_bit_len,
                        payload: Arc::from(f.payload),
                    });
                }
            }
            NetDeliveryMethod::ReliableUnordered
            | NetDeliveryMethod::ReliableSequenced
            | NetDeliveryMethod::ReliableOrdered => {
                let (cur_frames, cur_bytes) = self.total_queued_reliable();
                let add_frames = frags.len();
                let add_bytes: usize = frags.iter().map(|f| f.payload.len()).sum();
                if cur_frames.saturating_add(add_frames) > max_queued_frames
                    || cur_bytes.saturating_add(add_bytes) > max_queued_bytes
                {
                    bail!(
                        "peer {:?} reliable send queue overflow ({} + {} frames > {} or {} + {} bytes > {})",
                        self.id,
                        cur_frames,
                        add_frames,
                        max_queued_frames,
                        cur_bytes,
                        add_bytes,
                        max_queued_bytes
                    );
                }

                // Split borrow: temporarily move outgoing queue out, enqueue into sender, restore.
                let mut out = if is_ctrl {
                    std::mem::take(&mut self.outgoing_ctrl_frames)
                } else {
                    std::mem::take(&mut self.outgoing_bulk_frames)
                };
                let sender = self
                    .reliable_sender_mut(msg_type)
                    .expect("reliable delivery always maps to a ReliableSender");
                if front_of_queue {
                    sender.enqueue_front_batch(
                        frags.into_iter().map(|f| QueuedReliableFrame {
                            is_fragment: true,
                            payload_bit_len: f.payload_bit_len,
                            payload: Arc::from(f.payload),
                        }),
                        now,
                        &mut out,
                    );
                } else {
                    for f in frags {
                        sender.enqueue(
                            QueuedReliableFrame {
                                is_fragment: true,
                                payload_bit_len: f.payload_bit_len,
                                payload: Arc::from(f.payload),
                            },
                            now,
                            &mut out,
                        );
                    }
                }
                if is_ctrl {
                    self.outgoing_ctrl_frames = out;
                } else {
                    self.outgoing_bulk_frames = out;
                }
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
        for chunk in acks.chunks(max_per_frame).rev() {
            let mut buf = Vec::with_capacity(chunk.len() * 3);
            for &(orig_type, seq) in chunk {
                buf.push(orig_type);
                buf.extend_from_slice(&seq.to_le_bytes());
            }
            let bit_len = (chunk.len() * 24) as u16;
            self.outgoing_ctrl_frames.push_front(PeerFrame {
                msg_type: NetMessageType::Acknowledge,
                is_fragment: false,
                seq: 0,
                payload_bit_len: bit_len,
                payload: Arc::from(buf),
            });
        }
    }

    fn collect_all_retransmits(&mut self, now: Instant) {
        if !self.has_any_in_flight() {
            return;
        }
        let delay = self.resend_delay();
        let ch0_tlp = self.ch0_tlp_delay();
        self.rel_unordered_send.collect_retransmits(
            now,
            delay,
            None,
            MAX_RETRANSMIT_BACKOFF_SECS,
            &mut self.outgoing_bulk_frames,
        );
        let mut seq_mask = self.active_sequenced_mask;
        while seq_mask != 0 {
            let ch = seq_mask.trailing_zeros() as usize;
            seq_mask &= seq_mask - 1;
            if let Some(sender) = self.rel_sequenced_send[ch].as_deref_mut() {
                let out = if ch == 0 {
                    &mut self.outgoing_ctrl_frames
                } else {
                    &mut self.outgoing_bulk_frames
                };
                sender.collect_retransmits(now, delay, None, MAX_RETRANSMIT_BACKOFF_SECS, out);
            }
        }
        let mut ord_mask = self.active_ordered_mask;
        while ord_mask != 0 {
            let ch = ord_mask.trailing_zeros() as usize;
            ord_mask &= ord_mask - 1;
            if let Some(sender) = self.rel_ordered_send[ch].as_deref_mut() {
                if ch == 0 {
                    sender.collect_retransmits(
                        now,
                        delay,
                        Some(ch0_tlp),
                        MAX_CH0_RETRANSMIT_BACKOFF_SECS,
                        &mut self.outgoing_ctrl_frames,
                    );
                } else {
                    sender.collect_retransmits(
                        now,
                        delay,
                        None,
                        MAX_RETRANSMIT_BACKOFF_SECS,
                        &mut self.outgoing_bulk_frames,
                    );
                }
            }
        }
    }

    fn handle_ack_payload(&mut self, payload: &[u8], payload_bit_len: u16, now: Instant) {
        let count = (payload_bit_len as usize) / 24;
        if payload.len() < count * 3 {
            return;
        }
        let mut ctrl_out = std::mem::take(&mut self.outgoing_ctrl_frames);
        let mut bulk_out = std::mem::take(&mut self.outgoing_bulk_frames);
        for i in 0..count {
            let off = i * 3;
            let orig_byte = payload[off];
            let seq = u16::from_le_bytes([payload[off + 1], payload[off + 2]]);
            if let Ok(orig_type) = NetMessageType::from_u8(orig_byte) {
                let out = if is_ctrl_priority(orig_type) {
                    &mut ctrl_out
                } else {
                    &mut bulk_out
                };
                let sample = self
                    .reliable_sender_mut(orig_type)
                    .and_then(|sender| sender.on_ack(seq, now, out));
                if let Some(rtt) = sample {
                    self.update_rtt(rtt);
                }
            }
        }
        self.outgoing_ctrl_frames = ctrl_out;
        self.outgoing_bulk_frames = bulk_out;
    }

    fn release_data_frame(
        &mut self,
        frame: LidgrenFrame,
        now: Instant,
        server_frag_budget: usize,
        events: &mut Vec<LidgrenEvent>,
    ) {
        if self.fatal_disconnect.is_some() {
            return;
        }
        let Some((method, channel)) = frame.msg_type.delivery_method_and_channel() else {
            return;
        };

        let (payload, bit_len) = if frame.is_fragment {
            match self.reassembler.insert_with_budget(
                &frame.payload,
                frame.payload_bit_len,
                now,
                server_frag_budget,
            ) {
                Ok(Some(reassembled)) => (reassembled.payload, reassembled.bit_len),
                Ok(None) => return,
                Err(_) => return,
            }
        } else {
            (frame.payload, frame.payload_bit_len as usize)
        };

        let (final_payload, final_bit_len) = if let Some(enc) = self.encryption.as_mut() {
            match enc.decrypt_typed(&payload) {
                Ok(plain) => {
                    let bits = plain.len() * 8;
                    (plain, bits)
                }
                Err(DecryptErrorKind::Replay) => {
                    self.decrypt_errors = self.decrypt_errors.saturating_add(1);
                    return;
                }
                Err(kind) => {
                    self.decrypt_errors = self.decrypt_errors.saturating_add(1);
                    eprintln!(
                        "[dmrun-ss14::lidgren] peer {:?} ({}) fatal AEAD decrypt failure: {:?}",
                        self.id, self.addr, kind
                    );
                    self.fatal_disconnect =
                        Some("Transport encryption authentication failed".to_string());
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
        server_frag_budget: usize,
        events: &mut Vec<LidgrenEvent>,
    ) {
        match frame.msg_type {
            NetMessageType::UserUnreliable => {
                // RobustToolbox Lidgren runs with SuppressUnreliableUnorderedAcks == false,
                // enforcing a 128-packet flow-control window on NetUnreliableSenderChannel
                // (including client MsgStateAck). Match NetUnreliableUnorderedReceiver.cs:18.
                self.pending_acks
                    .push((frame.msg_type.to_u8(), frame.seq));
                self.release_data_frame(frame, now, server_frag_budget, events);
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
                    self.release_data_frame(frame, now, server_frag_budget, events);
                }
            }
            NetMessageType::UserReliableUnordered => {
                let (should_ack, should_deliver) = self.rel_unordered_recv.receive(frame.seq);
                if should_ack {
                    self.pending_acks
                        .push((frame.msg_type.to_u8(), frame.seq));
                }
                if should_deliver {
                    self.release_data_frame(frame, now, server_frag_budget, events);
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
                        self.release_data_frame(frame, now, server_frag_budget, events);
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
                    self.release_data_frame(rel_frame, now, server_frag_budget, events);
                    if self.fatal_disconnect.is_some() {
                        break;
                    }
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
    send_buf: Vec<u8>,
    pending_fragment_bytes: usize,
    pending_events: Vec<LidgrenEvent>,
    datagrams_sent: u64,
    bytes_sent: u64,
}

impl LidgrenServer {
    /// Bind a non-blocking UDP socket on `addr` and initialize the Lidgren server.
    pub fn bind(addr: SocketAddr, config: LidgrenConfig) -> Result<Self> {
        let socket = UdpSocket::bind(addr)
            .with_context(|| format!("failed to bind Lidgren UDP socket on {addr}"))?;
        Self::from_socket(socket, config)
    }

    /// Wrap an existing `UdpSocket` (switches it to non-blocking mode and raises
    /// `SO_SNDBUF` / `SO_RCVBUF` to 4 MiB with a 1 MiB fallback on a best-effort basis).
    pub fn from_socket(socket: UdpSocket, config: LidgrenConfig) -> Result<Self> {
        socket
            .set_nonblocking(true)
            .context("failed to set Lidgren UDP socket non-blocking")?;
        tune_udp_socket_buffers(&socket);
        Ok(Self {
            socket,
            config,
            start_time: Instant::now(),
            next_peer_id: 1,
            peers: HashMap::new(),
            addr_to_peer: HashMap::new(),
            recv_buf: vec![0u8; 65_536],
            send_buf: Vec::with_capacity(2048),
            pending_fragment_bytes: 0,
            pending_events: Vec::new(),
            datagrams_sent: 0,
            bytes_sent: 0,
        })
    }

    fn remove_peer_internal(&mut self, peer_id: PeerId) -> Option<LidgrenPeer> {
        let peer = self.peers.remove(&peer_id)?;
        self.addr_to_peer.remove(&peer.addr);
        self.pending_fragment_bytes = self
            .pending_fragment_bytes
            .saturating_sub(peer.reassembler.buffered_bytes());
        Some(peer)
    }

    #[inline]
    fn adjust_pending_fragment_bytes(&mut self, before: usize, after: usize) {
        if after >= before {
            self.pending_fragment_bytes = self
                .pending_fragment_bytes
                .saturating_add(after - before);
        } else {
            self.pending_fragment_bytes = self
                .pending_fragment_bytes
                .saturating_sub(before - after);
        }
    }

    /// Total UDP datagrams transmitted by this Lidgren server.
    #[inline]
    pub fn datagrams_sent(&self) -> u64 {
        self.datagrams_sent
    }

    /// Total UDP datagram payload bytes transmitted by this Lidgren server.
    #[inline]
    pub fn bytes_sent(&self) -> u64 {
        self.bytes_sent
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

    /// Enqueue an application payload (`payload_bits` exact bit length) onto `peer_id`
    /// without immediately flushing UDP datagrams. Call [`Self::flush_peer_now`] or
    /// [`Self::flush_all_peers`] to transmit queued frames packed into minimal datagrams.
    pub fn queue(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
    ) -> Result<()> {
        self.queue_at(peer_id, method, channel, payload, payload_bits, Instant::now())
    }

    /// Convenience wrapper around [`Self::queue`] for byte-aligned payloads.
    pub fn queue_bytes(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
    ) -> Result<()> {
        self.queue(peer_id, method, channel, payload, payload.len() * 8)
    }

    /// Enqueue an application payload using an explicit timestamp `now` without flushing.
    pub fn queue_at(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
        now: Instant,
    ) -> Result<()> {
        self.queue_at_with_priority(peer_id, method, channel, payload, payload_bits, now, false)
    }

    /// Enqueue an urgent `ReliableUnordered` payload (e.g. Lane-0 small visuals) at the front
    /// of the peer's `ReliableUnordered` send queue so it preempts in-flight bulk audio transfers.
    pub fn queue_reliable_unordered_urgent_at(
        &mut self,
        peer_id: PeerId,
        payload: &[u8],
        now: Instant,
    ) -> Result<()> {
        self.queue_at_with_priority(
            peer_id,
            NetDeliveryMethod::ReliableUnordered,
            0,
            payload,
            payload.len() * 8,
            now,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_at_with_priority(
        &mut self,
        peer_id: PeerId,
        method: NetDeliveryMethod,
        channel: u8,
        payload: &[u8],
        payload_bits: usize,
        now: Instant,
        urgent_unordered: bool,
    ) -> Result<()> {
        let max_frames = self.config.max_queued_reliable_frames;
        let max_bytes = self.config.max_queued_reliable_bytes;
        let peer = self
            .peers
            .get_mut(&peer_id)
            .ok_or_else(|| anyhow!("unknown peer {peer_id:?}"))?;
        if peer.state != PeerState::Connected {
            bail!("cannot send Data to peer {peer_id:?} before ConnectionEstablished");
        }
        match peer.queue_application_message(
            method,
            channel,
            payload,
            payload_bits,
            now,
            (max_frames, max_bytes),
            urgent_unordered,
        ) {
            Ok(()) => Ok(()),
            Err(err) => {
                if err.to_string().contains("reliable send queue overflow") {
                    eprintln!("[dmrun-ss14::lidgren] {err}; disconnecting stalled peer");
                    let reason = "Send queue overflow (stalled reader)";
                    if let Some(mut dropped) = self.remove_peer_internal(peer_id) {
                        if let Ok(frame) = encode_disconnect_frame(reason) {
                            dropped
                                .outgoing_ctrl_frames
                                .push_front(PeerFrame::from_lidgren(frame));
                            let (dgrams, bytes) =
                                Self::flush_peer(&self.socket, &mut self.send_buf, &mut dropped);
                            self.datagrams_sent = self.datagrams_sent.saturating_add(dgrams);
                            self.bytes_sent = self.bytes_sent.saturating_add(bytes);
                        }
                        if dropped.state == PeerState::Connected {
                            self.pending_events.push(LidgrenEvent::Disconnected {
                                peer_id,
                                reason: reason.to_string(),
                            });
                        }
                    }
                }
                Err(err)
            }
        }
    }

    /// Flush all queued outgoing frames for `peer_id` into MTU-packed UDP datagrams.
    /// Returns `(datagrams_sent, bytes_sent)` for this flush.
    pub fn flush_peer_now(&mut self, peer_id: PeerId) -> (u64, u64) {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return (0, 0);
        };
        let (dgrams, bytes) = Self::flush_peer(&self.socket, &mut self.send_buf, peer);
        self.datagrams_sent = self.datagrams_sent.saturating_add(dgrams);
        self.bytes_sent = self.bytes_sent.saturating_add(bytes);
        (dgrams, bytes)
    }

    /// Flush all queued outgoing frames for every connected peer.
    /// Returns total `(datagrams_sent, bytes_sent)` for this flush.
    pub fn flush_all_peers(&mut self) -> (u64, u64) {
        let mut total_dgrams = 0u64;
        let mut total_bytes = 0u64;
        for peer in self.peers.values_mut() {
            let (dgrams, bytes) = Self::flush_peer(&self.socket, &mut self.send_buf, peer);
            total_dgrams = total_dgrams.saturating_add(dgrams);
            total_bytes = total_bytes.saturating_add(bytes);
        }
        self.datagrams_sent = self.datagrams_sent.saturating_add(total_dgrams);
        self.bytes_sent = self.bytes_sent.saturating_add(total_bytes);
        (total_dgrams, total_bytes)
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
        self.queue_at(peer_id, method, channel, payload, payload_bits, now)?;
        self.flush_peer_now(peer_id);
        Ok(())
    }

    /// Send a `Disconnect(reason)` control frame to `peer_id` and remove the peer.
    pub fn disconnect(&mut self, peer_id: PeerId, reason: &str) -> Result<()> {
        let Some(mut peer) = self.remove_peer_internal(peer_id) else {
            bail!("unknown peer {peer_id:?}");
        };
        let frame = encode_disconnect_frame(reason)?;
        peer.outgoing_ctrl_frames
            .push_front(PeerFrame::from_lidgren(frame));
        let (dgrams, bytes) = Self::flush_peer(&self.socket, &mut self.send_buf, &mut peer);
        self.datagrams_sent = self.datagrams_sent.saturating_add(dgrams);
        self.bytes_sent = self.bytes_sent.saturating_add(bytes);
        Ok(())
    }

    /// Poll the UDP socket, advance timers (retransmits, keepalive pings, idle timeouts,
    /// fragment TTLs), flush outgoing datagrams, and return all resulting [`LidgrenEvent`]s.
    pub fn poll(&mut self, now: Instant) -> Vec<LidgrenEvent> {
        let mut events = std::mem::take(&mut self.pending_events);

        // 1. Drain available UDP datagrams without blocking (bounded per poll, zero per-datagram Vec alloc).
        let mut recv_buf = std::mem::take(&mut self.recv_buf);
        if recv_buf.len() < 65_536 {
            recv_buf.resize(65_536, 0);
        }
        let mut drained_dgrams = 0usize;
        let mut drained_bytes = 0usize;
        while drained_dgrams < MAX_POLL_DATAGRAMS && drained_bytes < MAX_POLL_BYTES {
            match self.socket.recv_from(&mut recv_buf) {
                Ok((len, addr)) => {
                    drained_dgrams += 1;
                    drained_bytes = drained_bytes.saturating_add(len);
                    self.handle_datagram(addr, &recv_buf[..len], now, &mut events);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::Interrupted
                            | ErrorKind::ConnectionReset
                            | ErrorKind::ConnectionRefused
                    ) =>
                {
                    drained_dgrams += 1;
                    continue;
                }
                Err(_) => break,
            }
        }
        self.recv_buf = recv_buf;

        // 2. Drive per-peer timers (timeouts, keepalive pings, retransmits, fragment expiry).
        let mut timed_out: Vec<(PeerId, String, bool)> = Vec::new();
        let mut evicted_frag_bytes = 0usize;
        for peer in self.peers.values_mut() {
            let frag_before = peer.reassembler.buffered_bytes();
            peer.reassembler.evict_expired(now);
            let frag_after = peer.reassembler.buffered_bytes();
            evicted_frag_bytes = evicted_frag_bytes.saturating_add(frag_before.saturating_sub(frag_after));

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
                        peer.outgoing_ctrl_frames.push_back(PeerFrame {
                            msg_type: NetMessageType::Ping,
                            is_fragment: false,
                            seq: 0,
                            payload_bit_len: 8,
                            payload: Arc::from([num]),
                        });
                    }
                    peer.collect_all_retransmits(now);
                }
            }

            let (dgrams, bytes) = Self::flush_peer(&self.socket, &mut self.send_buf, peer);
            self.datagrams_sent = self.datagrams_sent.saturating_add(dgrams);
            self.bytes_sent = self.bytes_sent.saturating_add(bytes);
        }
        self.pending_fragment_bytes = self.pending_fragment_bytes.saturating_sub(evicted_frag_bytes);

        // 3. Remove timed-out peers and emit Disconnected for established peers.
        for (peer_id, reason, was_connected) in timed_out {
            if self.remove_peer_internal(peer_id).is_some() && was_connected {
                events.push(LidgrenEvent::Disconnected { peer_id, reason });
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
        let mut stop = false;
        let _ = for_each_datagram_frame(datagram, |frame| {
            if stop {
                return;
            }
            match frame.msg_type {
                NetMessageType::Connect => {
                    self.handle_connect(addr, &frame, now, events);
                }
                NetMessageType::ConnectionEstablished => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        let connected_count = self
                            .peers
                            .values()
                            .filter(|p| p.state == PeerState::Connected)
                            .count();
                        let should_reject_full = self.peers.get(&peer_id).is_some_and(|p| {
                            p.state == PeerState::RespondedConnect
                                && connected_count >= self.config.max_peers
                        });
                        if should_reject_full {
                            let _ = self.disconnect(peer_id, "Server full");
                            stop = true;
                            return;
                        }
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
                                peer.outgoing_ctrl_frames
                                    .push_back(PeerFrame::from_lidgren(pong));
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
                            peer.handle_ack_payload(frame.payload, frame.payload_bit_len, now);
                        }
                    }
                }
                NetMessageType::Disconnect => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.remove_peer_internal(peer_id) {
                            let reason =
                                decode_disconnect_reason_parts(frame.payload, frame.payload_bit_len);
                            if peer.state == PeerState::Connected {
                                events.push(LidgrenEvent::Disconnected { peer_id, reason });
                            }
                        }
                    }
                }
                NetMessageType::ExpandMtuRequest => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            let probe_len = frame.payload.len();
                            if probe_len == 0 || probe_len > 8190 {
                                return;
                            }
                            // Lidgren ExpandMTUSuccess carries a 4-byte i32 probe length (32 bits).
                            // Keep server send MTU conservative (1200 IPv4 / 1408 IPv6) to avoid
                            // black-holing restricted paths from unverified inbound probes.
                            let bytes = (probe_len as i32).to_le_bytes();
                            peer.outgoing_ctrl_frames.push_back(PeerFrame {
                                msg_type: NetMessageType::ExpandMtuSuccess,
                                is_fragment: false,
                                seq: 0,
                                payload_bit_len: 32,
                                payload: Arc::from(bytes),
                            });
                        }
                    }
                }
                mt if mt.is_user_data() => {
                    if let Some(&peer_id) = self.addr_to_peer.get(&addr) {
                        let server_frag_budget = self
                            .config
                            .max_server_pending_fragment_bytes
                            .saturating_sub(self.pending_fragment_bytes);
                        let mut frag_delta: Option<(usize, usize)> = None;
                        let mut fatal_reason: Option<String> = None;
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.last_heard = now;
                            if peer.state == PeerState::Connected {
                                let owned = LidgrenFrame {
                                    msg_type: frame.msg_type,
                                    is_fragment: frame.is_fragment,
                                    seq: frame.seq,
                                    payload_bit_len: frame.payload_bit_len,
                                    payload: frame.payload.to_vec(),
                                };
                                let before = peer.reassembler.buffered_bytes();
                                peer.handle_user_frame(owned, now, server_frag_budget, events);
                                let after = peer.reassembler.buffered_bytes();
                                frag_delta = Some((before, after));
                                fatal_reason = peer.fatal_disconnect.take();
                            }
                        }
                        if let Some((before, after)) = frag_delta {
                            self.adjust_pending_fragment_bytes(before, after);
                        }
                        if let Some(reason) = fatal_reason {
                            let _ = self.disconnect(peer_id, &reason);
                            events.push(LidgrenEvent::Disconnected { peer_id, reason });
                            stop = true;
                        }
                    }
                }
                _ => {}
            }
        });
    }

    fn handle_connect(
        &mut self,
        addr: SocketAddr,
        frame: &LidgrenFrameRef<'_>,
        now: Instant,
        events: &mut Vec<LidgrenEvent>,
    ) {
        let Ok(mut reader) = BitReader::with_bit_len(frame.payload, frame.payload_bit_len as usize)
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
            if let Some(existing) = self.peers.get(&existing_id) {
                if existing.remote_uid == client_uid {
                    if let Some(peer) = self.peers.get_mut(&existing_id) {
                        peer.last_heard = now;
                        if let Ok(rf) = resp_frame {
                            peer.outgoing_ctrl_frames
                                .push_back(PeerFrame::from_lidgren(rf));
                        }
                    }
                    return;
                }
                // Ignore spoofed Connect with a different UID for an active Connected peer
                // that received traffic within the last 5 seconds.
                if existing.state == PeerState::Connected
                    && now.saturating_duration_since(existing.last_heard)
                        < ACTIVE_PEER_CONNECT_PROTECT
                {
                    return;
                }
            }
            // Different client UID on stale/half-open SocketAddr -> replace session.
            if let Some(old) = self.remove_peer_internal(existing_id) {
                if old.state == PeerState::Connected {
                    events.push(LidgrenEvent::Disconnected {
                        peer_id: existing_id,
                        reason: "Reconnected with new unique identifier".to_string(),
                    });
                }
            }
        }

        let pending_handshakes = self
            .peers
            .values()
            .filter(|p| p.state == PeerState::RespondedConnect)
            .count();
        if pending_handshakes >= self.config.max_pending_handshakes {
            return;
        }
        let connected_peers = self.peers.len() - pending_handshakes;
        if connected_peers >= self.config.max_peers {
            return;
        }
        if !addr.ip().is_loopback() {
            let ip_count = self
                .peers
                .values()
                .filter(|p| p.addr.ip() == addr.ip())
                .count();
            if ip_count >= self.config.max_peers_per_ip {
                return;
            }
        }

        let peer_id = PeerId(self.next_peer_id);
        self.next_peer_id += 1;
        let mtu = self.default_mtu_for(addr);
        let mut peer = LidgrenPeer::new(peer_id, addr, client_uid, hail, mtu, now);
        if let Ok(rf) = resp_frame {
            peer.outgoing_ctrl_frames
                .push_back(PeerFrame::from_lidgren(rf));
        }
        self.addr_to_peer.insert(addr, peer_id);
        self.peers.insert(peer_id, peer);
    }

    fn flush_queue_with<F>(
        queue: &mut VecDeque<PeerFrame>,
        mtu: usize,
        max_datagrams: usize,
        max_bytes: usize,
        send_buf: &mut Vec<u8>,
        mut send_fn: F,
    ) -> (u64, u64, bool)
    where
        F: FnMut(&[u8]) -> std::io::Result<usize>,
    {
        let mut dgrams_sent = 0u64;
        let mut bytes_sent = 0u64;

        while !queue.is_empty() && (dgrams_sent as usize) < max_datagrams {
            if max_bytes > 0 && dgrams_sent > 0 && (bytes_sent as usize) >= max_bytes {
                break;
            }

            send_buf.clear();
            let mut packed = 0usize;
            let mut encode_failed = false;

            for frame in queue.iter() {
                let flen = frame.encoded_len();
                if packed > 0 && send_buf.len() + flen > mtu {
                    break;
                }
                if encode_frame_parts_into(
                    frame.msg_type,
                    frame.is_fragment,
                    frame.seq,
                    frame.payload_bit_len,
                    &frame.payload,
                    send_buf,
                )
                .is_err()
                {
                    encode_failed = true;
                    break;
                }
                packed += 1;
            }

            if encode_failed && packed == 0 {
                // Drop a single unencodable frame so it cannot wedge the queue forever.
                queue.pop_front();
                send_buf.clear();
                continue;
            }

            if packed == 0 || send_buf.is_empty() {
                break;
            }

            match send_fn(send_buf) {
                Ok(n) => {
                    queue.drain(..packed);
                    dgrams_sent += 1;
                    bytes_sent += n as u64;
                    send_buf.clear();
                }
                Err(e) if is_transient_send_backpressure(&e) => {
                    // Preserve every unsent frame in place at the front of `queue` and stop
                    // flushing this peer for the current poll tick.
                    send_buf.clear();
                    return (dgrams_sent, bytes_sent, true);
                }
                Err(_) => {
                    queue.drain(..packed);
                    send_buf.clear();
                }
            }
        }

        (dgrams_sent, bytes_sent, false)
    }

    fn flush_peer_with<F>(
        peer: &mut LidgrenPeer,
        send_buf: &mut Vec<u8>,
        mut send_fn: F,
    ) -> (u64, u64)
    where
        F: FnMut(&[u8], SocketAddr) -> std::io::Result<usize>,
    {
        peer.drain_acks_into_outgoing();
        if peer.outgoing_ctrl_frames.is_empty() && peer.outgoing_bulk_frames.is_empty() {
            return (0, 0);
        }
        let mtu = peer.mtu;
        let addr = peer.addr;

        // 1. Drain control + channel-0 frames first (up to generous burst cap).
        let (ctrl_dgrams, ctrl_bytes, hit_bp) = Self::flush_queue_with(
            &mut peer.outgoing_ctrl_frames,
            mtu,
            MAX_CTRL_DATAGRAMS_PER_FLUSH,
            0,
            send_buf,
            |buf| send_fn(buf, addr),
        );
        if hit_bp || !peer.outgoing_ctrl_frames.is_empty() || peer.outgoing_bulk_frames.is_empty() {
            return (ctrl_dgrams, ctrl_bytes);
        }

        // 2. Pace bulk frames (channel >= 1 & ReliableUnordered) so large media/browse
        //    bursts never overflow client SO_RCVBUF or starve control/state updates.
        let (bulk_dgrams, bulk_bytes, _) = Self::flush_queue_with(
            &mut peer.outgoing_bulk_frames,
            mtu,
            MAX_BULK_DATAGRAMS_PER_FLUSH,
            MAX_BULK_BYTES_PER_FLUSH,
            send_buf,
            |buf| send_fn(buf, addr),
        );
        (
            ctrl_dgrams.saturating_add(bulk_dgrams),
            ctrl_bytes.saturating_add(bulk_bytes),
        )
    }

    fn flush_peer(socket: &UdpSocket, send_buf: &mut Vec<u8>, peer: &mut LidgrenPeer) -> (u64, u64) {
        Self::flush_peer_with(peer, send_buf, |buf, addr| socket.send_to(buf, addr))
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

fn decode_disconnect_reason_parts(payload: &[u8], payload_bit_len: u16) -> String {
    if payload_bit_len == 0 {
        return String::new();
    }
    BitReader::with_bit_len(payload, payload_bit_len as usize)
        .and_then(|mut r| r.read_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::packet::decode_datagram;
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

    #[test]
    fn batched_queue_and_flush_packs_multiple_frames_into_single_datagram_and_tracks_counters() {
        let mut server =
            LidgrenServer::bind("127.0.0.1:0".parse().unwrap(), LidgrenConfig::default()).unwrap();
        let srv_addr = server.local_addr().unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let now = Instant::now();
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 7777, 0.0, &[])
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

        let dgrams_before = server.datagrams_sent();
        let bytes_before = server.bytes_sent();

        // Queue 4 small reliable frames without flushing yet
        for i in 0..4u8 {
            let payload = vec![0xA0 + i; 32];
            server
                .queue_bytes(peer_id, NetDeliveryMethod::ReliableOrdered, 0, &payload)
                .unwrap();
        }
        assert_eq!(
            server.datagrams_sent(),
            dgrams_before,
            "queue_bytes must not emit datagrams until flushed"
        );

        let (sent_dgrams, sent_bytes) = server.flush_peer_now(peer_id);
        assert_eq!(
            sent_dgrams, 1,
            "4 small queued frames should pack into a single UDP datagram"
        );
        assert!(sent_bytes > 4 * 32);
        assert_eq!(server.datagrams_sent(), dgrams_before + 1);
        assert_eq!(server.bytes_sent(), bytes_before + sent_bytes);

        let frames = recv_frames(&client);
        assert_eq!(frames.len(), 4);
        for (i, frame) in frames.iter().enumerate() {
            assert_eq!(frame.msg_type, NetMessageType::UserReliableOrdered(0));
            assert_eq!(frame.seq, i as u16);
            assert_eq!(frame.payload, vec![0xA0 + i as u8; 32]);
        }
    }

    #[test]
    fn expand_mtu_success_uses_4_byte_i32_and_preserves_conservative_server_mtu() {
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
                &encode_connect_frame("RobustToolbox", 5555, 0.0, &[])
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
        let initial_mtu = server.peer(peer_id).unwrap().mtu();
        assert_eq!(initial_mtu, DEFAULT_IPV4_MTU);

        // 1. Valid ExpandMtuRequest (1200-byte probe) -> ExpandMtuSuccess with 4-byte i32(1200), 32 bits
        let probe = LidgrenFrame::from_bytes(
            NetMessageType::ExpandMtuRequest,
            0,
            vec![0x5Au8; 1200],
        )
        .unwrap();
        client.send_to(&probe.encode().unwrap(), srv_addr).unwrap();
        assert!(server.poll(now).is_empty());

        let resp_frames = recv_frames(&client);
        assert_eq!(resp_frames.len(), 1);
        assert_eq!(resp_frames[0].msg_type, NetMessageType::ExpandMtuSuccess);
        assert_eq!(resp_frames[0].payload_bit_len, 32);
        assert_eq!(resp_frames[0].payload.len(), 4);
        assert_eq!(
            i32::from_le_bytes(resp_frames[0].payload[..4].try_into().unwrap()),
            1200
        );
        // Conservative send MTU must NOT be inflated by an unverified inbound probe!
        assert_eq!(server.peer(peer_id).unwrap().mtu(), initial_mtu);

        // 2. Zero-length probe (0 bytes) must be silently rejected (no ExpandMtuSuccess)
        let empty_probe =
            LidgrenFrame::from_bytes(NetMessageType::ExpandMtuRequest, 0, Vec::new()).unwrap();
        client
            .send_to(&empty_probe.encode().unwrap(), srv_addr)
            .unwrap();
        assert!(server.poll(now).is_empty());
        client
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        let mut tmp = [0u8; 64];
        assert!(client.recv_from(&mut tmp).is_err());
    }

    #[test]
    fn aead_auth_failure_disconnects_peer_and_spoofed_connect_is_ignored_within_5s() {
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
                &encode_connect_frame("RobustToolbox", 8888, 0.0, &[])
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

        // 1. Spoofed Connect with different UID within 5s must be ignored (active peer stays connected!)
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 9999, 0.5, &[])
                    .unwrap()
                    .encode()
                    .unwrap(),
                srv_addr,
            )
            .unwrap();
        assert!(server.poll(now + Duration::from_secs(2)).is_empty());
        assert_eq!(server.peer_count(), 1);
        assert!(server.peer(peer_id).unwrap().is_connected());

        // 2. Enable AEAD encryption, then send a tampered Poly1305 frame -> peer MUST be disconnected!
        let secret = [0x44u8; 32];
        let mut cli_enc = NetEncryption::new_client(&secret);
        server
            .enable_encryption(peer_id, NetEncryption::new_server(&secret))
            .unwrap();

        let mut ct = cli_enc.encrypt(b"corrupt me").unwrap();
        let last = ct.len() - 1;
        ct[last] ^= 0xFF;
        let bad_frame =
            LidgrenFrame::from_bytes(NetMessageType::UserReliableOrdered(0), 0, ct).unwrap();
        client
            .send_to(&bad_frame.encode().unwrap(), srv_addr)
            .unwrap();

        let events = server.poll(now + Duration::from_secs(2));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LidgrenEvent::Disconnected { peer_id: p, .. } if *p == peer_id)),
            "AEAD auth failure must disconnect peer, got {events:?}"
        );
        assert_eq!(server.peer_count(), 0);
    }

    #[test]
    fn fast_retransmit_on_ack_holes_and_exponential_backoff() {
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

        let mut now = Instant::now();
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 6161, 0.0, &[])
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

        // Send 4 reliable frames (seqs 0, 1, 2, 3)
        for i in 0..4u8 {
            server
                .queue_at(
                    peer_id,
                    NetDeliveryMethod::ReliableOrdered,
                    0,
                    &[i; 16],
                    16 * 8,
                    now,
                )
                .unwrap();
        }
        server.flush_peer_now(peer_id);
        let initial = recv_frames(&client);
        assert_eq!(initial.len(), 4);

        // ACK seqs 1, 2, 3 after 50ms RTT (leaving hole at seq 0) -> immediate fast-retransmit of seq 0!
        now += Duration::from_millis(50);
        let mut ack_payload = Vec::new();
        for seq in 1u16..=3 {
            ack_payload.push(NetMessageType::UserReliableOrdered(0).to_u8());
            ack_payload.extend_from_slice(&seq.to_le_bytes());
        }
        let ack_frame = LidgrenFrame {
            msg_type: NetMessageType::Acknowledge,
            is_fragment: false,
            seq: 0,
            payload_bit_len: (ack_payload.len() * 8) as u16,
            payload: ack_payload,
        };
        client
            .send_to(&ack_frame.encode().unwrap(), srv_addr)
            .unwrap();
        // Fast-retransmit fires immediately on the 3rd out-of-order ACK (< 125ms base delay)!
        assert!(server.poll(now).is_empty());
        let fast_retx = recv_frames(&client);
        assert_eq!(fast_retx.len(), 1);
        assert_eq!(fast_retx[0].seq, 0);

        // Exponential backoff: with rtt=50ms, base_delay=125ms; after send_count=2, delay is
        // 125ms * 1.5 = 187.5ms. At +140ms must NOT retransmit; at +200ms MUST retransmit!
        now += Duration::from_millis(140);
        assert!(server.poll(now).is_empty());
        client
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        let mut tmp = [0u8; 64];
        assert!(client.recv_from(&mut tmp).is_err());

        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        now += Duration::from_millis(60); // total +200ms
        assert!(server.poll(now).is_empty());
        let backoff_retx = recv_frames(&client);
        assert_eq!(backoff_retx.len(), 1);
        assert_eq!(backoff_retx[0].seq, 0);

        // After send_count=3, delay grows to 125ms * 1.5^2 = 281.25ms:
        // at +220ms must NOT retransmit; at +300ms MUST retransmit!
        now += Duration::from_millis(220);
        assert!(server.poll(now).is_empty());
        client
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        assert!(client.recv_from(&mut tmp).is_err());

        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        now += Duration::from_millis(80); // total +300ms
        assert!(server.poll(now).is_empty());
        let backoff_retx2 = recv_frames(&client);
        assert_eq!(backoff_retx2.len(), 1);
        assert_eq!(backoff_retx2[0].seq, 0);
    }

    #[test]
    fn flush_peer_retains_frames_on_wouldblock_without_dropping() {
        let now = Instant::now();
        let addr: SocketAddr = "127.0.0.1:42000".parse().unwrap();
        let mut peer = LidgrenPeer::new(PeerId(1), addr, 123, Vec::new(), 1200, now);
        peer.state = PeerState::Connected;

        for i in 0..3u8 {
            peer.outgoing_ctrl_frames.push_back(PeerFrame {
                msg_type: NetMessageType::UserReliableOrdered(0),
                is_fragment: false,
                seq: u16::from(i),
                payload_bit_len: 16 * 8,
                payload: Arc::from(vec![0xB0 + i; 16]),
            });
        }
        peer.outgoing_bulk_frames.push_back(PeerFrame {
            msg_type: NetMessageType::UserReliableUnordered,
            is_fragment: false,
            seq: 0,
            payload_bit_len: 32 * 8,
            payload: Arc::from(vec![0xEE; 32]),
        });

        let mut send_buf = Vec::with_capacity(2048);

        // Simulate kernel WouldBlock on the first send attempt: ZERO frames may be dropped,
        // and bulk queue must remain untouched until ctrl clears.
        let (dgrams, bytes) = LidgrenServer::flush_peer_with(&mut peer, &mut send_buf, |_, _| {
            Err(std::io::Error::from(ErrorKind::WouldBlock))
        });
        assert_eq!((dgrams, bytes), (0, 0));
        assert_eq!(peer.outgoing_ctrl_len(), 3);
        assert_eq!(peer.outgoing_bulk_len(), 1);

        // Now allow sends to succeed: all 3 ctrl frames + 1 bulk frame must arrive intact.
        let mut emitted: Vec<Vec<LidgrenFrame>> = Vec::new();
        let (dgrams2, bytes2) =
            LidgrenServer::flush_peer_with(&mut peer, &mut send_buf, |buf, _| {
                emitted.push(decode_datagram(buf).expect("valid datagram"));
                Ok(buf.len())
            });
        assert_eq!(dgrams2, 2);
        assert!(bytes2 > 0);
        assert_eq!(peer.outgoing_ctrl_len(), 0);
        assert_eq!(peer.outgoing_bulk_len(), 0);
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0].len(), 3);
        for (i, frame) in emitted[0].iter().enumerate() {
            assert_eq!(frame.msg_type, NetMessageType::UserReliableOrdered(0));
            assert_eq!(frame.seq, i as u16);
            assert_eq!(frame.payload, vec![0xB0 + i as u8; 16]);
        }
        assert_eq!(emitted[1].len(), 1);
        assert_eq!(emitted[1][0].msg_type, NetMessageType::UserReliableUnordered);
        assert_eq!(emitted[1][0].payload, vec![0xEE; 32]);
    }

    #[test]
    fn flush_peer_prioritizes_ch0_ahead_of_bulk_and_paces_bulk_burst() {
        let now = Instant::now();
        let addr: SocketAddr = "127.0.0.1:42001".parse().unwrap();
        let mut peer = LidgrenPeer::new(PeerId(2), addr, 456, Vec::new(), 1200, now);
        peer.state = PeerState::Connected;

        // Queue 40 MTU-sized bulk frames FIRST (~40 KiB > 30 KiB / 24-dgram cap).
        for i in 0..40u16 {
            peer.outgoing_bulk_frames.push_back(PeerFrame {
                msg_type: NetMessageType::UserReliableUnordered,
                is_fragment: true,
                seq: i,
                payload_bit_len: 1000 * 8,
                payload: Arc::from(vec![0x55; 1000]),
            });
        }
        // Queue 2 channel-0 control/state frames AFTER the bulk burst.
        for i in 0..2u16 {
            peer.outgoing_ctrl_frames.push_back(PeerFrame {
                msg_type: NetMessageType::UserReliableOrdered(0),
                is_fragment: false,
                seq: i,
                payload_bit_len: 24 * 8,
                payload: Arc::from(vec![0xC0 + i as u8; 24]),
            });
        }

        let mut send_buf = Vec::with_capacity(2048);
        let mut emitted: Vec<Vec<LidgrenFrame>> = Vec::new();
        let (dgrams, _) = LidgrenServer::flush_peer_with(&mut peer, &mut send_buf, |buf, _| {
            emitted.push(decode_datagram(buf).expect("valid datagram"));
            Ok(buf.len())
        });

        // First datagram MUST carry the ch-0 frames, ahead of all 40 queued bulk frames.
        assert!(!emitted.is_empty());
        assert_eq!(emitted[0].len(), 2);
        assert_eq!(emitted[0][0].msg_type, NetMessageType::UserReliableOrdered(0));
        assert_eq!(emitted[0][1].msg_type, NetMessageType::UserReliableOrdered(0));
        assert_eq!(peer.outgoing_ctrl_len(), 0);

        // Bulk burst must be paced (<= MAX_BULK_DATAGRAMS_PER_FLUSH) with remainder retained.
        let bulk_emitted = (dgrams as usize) - 1;
        assert!((1..=MAX_BULK_DATAGRAMS_PER_FLUSH).contains(&bulk_emitted));
        assert_eq!(peer.outgoing_bulk_len(), 40 - bulk_emitted);
    }

    #[test]
    fn channel0_backoff_is_bounded_and_tail_packet_uses_fast_tlp() {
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

        let mut now = Instant::now();
        client
            .send_to(
                &encode_connect_frame("RobustToolbox", 7171, 0.0, &[])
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

        // 1. Tail-loss probe: default rtt=50ms -> min_rto = max(2*50ms, 50ms) = 100ms
        //    (faster than the 125ms non-tail base_resend_delay).
        server
            .send_at(
                peer_id,
                NetDeliveryMethod::ReliableOrdered,
                0,
                b"tail-state",
                b"tail-state".len() * 8,
                now,
            )
            .unwrap();
        let initial = recv_frames(&client);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].seq, 0);

        now += Duration::from_millis(105);
        assert!(server.poll(now).is_empty());
        let tlp_retx = recv_frames(&client);
        assert_eq!(tlp_retx.len(), 1);
        assert_eq!(tlp_retx[0].seq, 0);

        // 2. Repeatedly miss ACKs so backoff saturates; ch-0 must remain capped at <= 0.5s!
        for _ in 0..8 {
            now += Duration::from_millis(510);
            assert!(server.poll(now).is_empty());
            let retx = recv_frames(&client);
            assert_eq!(retx.len(), 1);
            assert_eq!(retx[0].seq, 0);
        }
    }
}
