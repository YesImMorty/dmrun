//! Lidgren Network Gen3 packet header, message types, and multi-frame datagram codec.
//!
//! Wire format of each frame inside a UDP datagram:
//! `[u8 msg_type][u16_le (seq << 1) | is_fragment][u16_le payload_bit_len][payload bytes]`
//! where `payload.len() == ceil(payload_bit_len / 8)`.

use anyhow::{bail, Result};

/// Fixed 5-byte Lidgren frame header size.
pub const FRAME_HEADER_BYTES: usize = 5;

/// Number of channels for sequenced / reliable-sequenced / reliable-ordered delivery.
pub const NUM_CHANNELS: u8 = 32;

/// Lidgren sequence space modulus (`0..1024`).
pub const NUM_SEQUENCE_NUMBERS: u16 = 1024;

/// Default Lidgren delivery methods for user application payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetDeliveryMethod {
    Unreliable,
    UnreliableSequenced,
    ReliableUnordered,
    ReliableSequenced,
    ReliableOrdered,
}

/// Exact Lidgren `NetMessageType` byte discriminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetMessageType {
    Unconnected,
    UserUnreliable,
    UserSequenced(u8),
    UserReliableUnordered,
    UserReliableSequenced(u8),
    UserReliableOrdered(u8),
    Ping,
    Pong,
    Connect,
    ConnectResponse,
    ConnectionEstablished,
    Acknowledge,
    Disconnect,
    ExpandMtuRequest,
    ExpandMtuSuccess,
    /// Benign Lidgren library message types (`128`, `136..=139`, `142..=143`)
    /// recognized and safely skipped during datagram decoding.
    OtherLibrary(u8),
}

impl NetMessageType {
    /// Decode a raw Lidgren message type byte.
    pub fn from_u8(raw: u8) -> Result<Self> {
        match raw {
            0 => Ok(Self::Unconnected),
            1 => Ok(Self::UserUnreliable),
            2..=33 => Ok(Self::UserSequenced(raw - 2)),
            34 => Ok(Self::UserReliableUnordered),
            35..=66 => Ok(Self::UserReliableSequenced(raw - 35)),
            67..=98 => Ok(Self::UserReliableOrdered(raw - 67)),
            128 | 136..=139 | 142..=143 => Ok(Self::OtherLibrary(raw)),
            129 => Ok(Self::Ping),
            130 => Ok(Self::Pong),
            131 => Ok(Self::Connect),
            132 => Ok(Self::ConnectResponse),
            133 => Ok(Self::ConnectionEstablished),
            134 => Ok(Self::Acknowledge),
            135 => Ok(Self::Disconnect),
            140 => Ok(Self::ExpandMtuRequest),
            141 => Ok(Self::ExpandMtuSuccess),
            other => bail!("unsupported Lidgren NetMessageType byte: {other}"),
        }
    }

    /// Encode this message type to its exact wire byte.
    #[inline]
    pub fn to_u8(self) -> u8 {
        match self {
            Self::Unconnected => 0,
            Self::UserUnreliable => 1,
            Self::UserSequenced(ch) => 2 + ch,
            Self::UserReliableUnordered => 34,
            Self::UserReliableSequenced(ch) => 35 + ch,
            Self::UserReliableOrdered(ch) => 67 + ch,
            Self::Ping => 129,
            Self::Pong => 130,
            Self::Connect => 131,
            Self::ConnectResponse => 132,
            Self::ConnectionEstablished => 133,
            Self::Acknowledge => 134,
            Self::Disconnect => 135,
            Self::ExpandMtuRequest => 140,
            Self::ExpandMtuSuccess => 141,
            Self::OtherLibrary(raw) => raw,
        }
    }

    /// Convert a `(NetDeliveryMethod, channel)` pair into its user `NetMessageType`.
    pub fn from_delivery(method: NetDeliveryMethod, channel: u8) -> Result<Self> {
        match method {
            NetDeliveryMethod::Unreliable => {
                if channel != 0 {
                    bail!("Unreliable delivery only supports channel 0, got {channel}");
                }
                Ok(Self::UserUnreliable)
            }
            NetDeliveryMethod::UnreliableSequenced => {
                if channel >= NUM_CHANNELS {
                    bail!("channel {channel} out of range (0..{NUM_CHANNELS})");
                }
                Ok(Self::UserSequenced(channel))
            }
            NetDeliveryMethod::ReliableUnordered => {
                if channel != 0 {
                    bail!("ReliableUnordered delivery only supports channel 0, got {channel}");
                }
                Ok(Self::UserReliableUnordered)
            }
            NetDeliveryMethod::ReliableSequenced => {
                if channel >= NUM_CHANNELS {
                    bail!("channel {channel} out of range (0..{NUM_CHANNELS})");
                }
                Ok(Self::UserReliableSequenced(channel))
            }
            NetDeliveryMethod::ReliableOrdered => {
                if channel >= NUM_CHANNELS {
                    bail!("channel {channel} out of range (0..{NUM_CHANNELS})");
                }
                Ok(Self::UserReliableOrdered(channel))
            }
        }
    }

    /// Extract `(NetDeliveryMethod, channel)` if this is a user data message (`1..=98`).
    #[inline]
    pub fn delivery_method_and_channel(self) -> Option<(NetDeliveryMethod, u8)> {
        match self {
            Self::UserUnreliable => Some((NetDeliveryMethod::Unreliable, 0)),
            Self::UserSequenced(ch) => Some((NetDeliveryMethod::UnreliableSequenced, ch)),
            Self::UserReliableUnordered => Some((NetDeliveryMethod::ReliableUnordered, 0)),
            Self::UserReliableSequenced(ch) => Some((NetDeliveryMethod::ReliableSequenced, ch)),
            Self::UserReliableOrdered(ch) => Some((NetDeliveryMethod::ReliableOrdered, ch)),
            _ => None,
        }
    }

    /// True if this is a user data message (`1..=98`).
    #[inline]
    pub fn is_user_data(self) -> bool {
        self.delivery_method_and_channel().is_some()
    }

    /// True if this message type uses Lidgren reliable delivery and ACKs (`34..=98`).
    #[inline]
    pub fn is_reliable(self) -> bool {
        matches!(
            self,
            Self::UserReliableUnordered
                | Self::UserReliableSequenced(_)
                | Self::UserReliableOrdered(_)
        )
    }
}

/// Signed modular distance `nr - expected` in `[-512, 511]` for mod-1024 Lidgren sequence numbers.
#[inline]
pub fn relative_sequence_number(nr: u16, expected: u16) -> i32 {
    let mut diff = i32::from(nr % NUM_SEQUENCE_NUMBERS) - i32::from(expected % NUM_SEQUENCE_NUMBERS);
    if diff < -(NUM_SEQUENCE_NUMBERS as i32 / 2) {
        diff += NUM_SEQUENCE_NUMBERS as i32;
    } else if diff >= (NUM_SEQUENCE_NUMBERS as i32 / 2) {
        diff -= NUM_SEQUENCE_NUMBERS as i32;
    }
    diff
}

/// A single framed message inside a Lidgren UDP datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LidgrenFrame {
    pub msg_type: NetMessageType,
    pub is_fragment: bool,
    pub seq: u16,
    pub payload_bit_len: u16,
    pub payload: Vec<u8>,
}

impl LidgrenFrame {
    /// Construct a new frame, validating that `payload.len() >= ceil(payload_bit_len / 8)`.
    pub fn new(
        msg_type: NetMessageType,
        is_fragment: bool,
        seq: u16,
        payload_bit_len: u16,
        mut payload: Vec<u8>,
    ) -> Result<Self> {
        let needed_bytes = (payload_bit_len as usize).div_ceil(8);
        if payload.len() < needed_bytes {
            bail!(
                "LidgrenFrame payload too small: {} bytes for {} bits (need {} bytes)",
                payload.len(),
                payload_bit_len,
                needed_bytes
            );
        }
        if seq >= 0x8000 {
            bail!("LidgrenFrame sequence number {seq} exceeds 15-bit wire field");
        }
        payload.truncate(needed_bytes);
        Ok(Self {
            msg_type,
            is_fragment,
            seq,
            payload_bit_len,
            payload,
        })
    }

    /// Construct a byte-aligned non-fragment control or data frame.
    pub fn from_bytes(msg_type: NetMessageType, seq: u16, payload: Vec<u8>) -> Result<Self> {
        let bit_len = payload
            .len()
            .checked_mul(8)
            .and_then(|bits| u16::try_from(bits).ok())
            .ok_or_else(|| anyhow::anyhow!("payload length {} exceeds single-frame bit cap", payload.len()))?;
        Self::new(msg_type, false, seq, bit_len, payload)
    }

    /// Encoded wire size of this frame in bytes (`5 + ceil(payload_bit_len / 8)`).
    #[inline]
    pub fn encoded_len(&self) -> usize {
        FRAME_HEADER_BYTES + (self.payload_bit_len as usize).div_ceil(8)
    }

    /// Append this frame's wire bytes to `dst`.
    pub fn encode_into(&self, dst: &mut Vec<u8>) -> Result<()> {
        if self.seq >= 0x8000 {
            bail!("LidgrenFrame seq {} exceeds 15-bit wire field", self.seq);
        }
        let payload_bytes = (self.payload_bit_len as usize).div_ceil(8);
        if self.payload.len() < payload_bytes {
            bail!(
                "LidgrenFrame payload has {} bytes, expected at least {} for {} bits",
                self.payload.len(),
                payload_bytes,
                self.payload_bit_len
            );
        }
        let seq_and_frag = (self.seq << 1) | u16::from(self.is_fragment);
        dst.reserve(FRAME_HEADER_BYTES + payload_bytes);
        dst.push(self.msg_type.to_u8());
        dst.extend_from_slice(&seq_and_frag.to_le_bytes());
        dst.extend_from_slice(&self.payload_bit_len.to_le_bytes());
        dst.extend_from_slice(&self.payload[..payload_bytes]);
        Ok(())
    }

    /// Encode this single frame into a standalone byte vector.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.encoded_len());
        self.encode_into(&mut out)?;
        Ok(out)
    }
}

/// Pack one or more `LidgrenFrame`s back-to-back into UDP datagrams up to `mtu` bytes.
///
/// If a single frame itself exceeds `mtu`, it is placed alone in its own datagram
/// (callers should fragment oversized payloads before packing).
pub fn encode_datagrams(frames: &[LidgrenFrame], mtu: usize) -> Result<Vec<Vec<u8>>> {
    let mut datagrams = Vec::new();
    let mut current = Vec::new();

    for frame in frames {
        let flen = frame.encoded_len();
        if !current.is_empty() && current.len() + flen > mtu {
            datagrams.push(std::mem::take(&mut current));
        }
        frame.encode_into(&mut current)?;
    }
    if !current.is_empty() {
        datagrams.push(current);
    }
    Ok(datagrams)
}

/// Zero-copy borrowed view of a single framed message inside an incoming UDP datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LidgrenFrameRef<'a> {
    pub msg_type: NetMessageType,
    pub is_fragment: bool,
    pub seq: u16,
    pub payload_bit_len: u16,
    pub payload: &'a [u8],
}

/// Append a raw frame header + payload slice directly into `dst` without allocating an intermediate `LidgrenFrame`.
#[inline]
pub fn encode_frame_parts_into(
    msg_type: NetMessageType,
    is_fragment: bool,
    seq: u16,
    payload_bit_len: u16,
    payload: &[u8],
    dst: &mut Vec<u8>,
) -> Result<()> {
    if seq >= 0x8000 {
        bail!("LidgrenFrame seq {seq} exceeds 15-bit wire field");
    }
    let payload_bytes = (payload_bit_len as usize).div_ceil(8);
    if payload.len() < payload_bytes {
        bail!(
            "LidgrenFrame payload has {} bytes, expected at least {} for {} bits",
            payload.len(),
            payload_bytes,
            payload_bit_len
        );
    }
    let seq_and_frag = (seq << 1) | u16::from(is_fragment);
    dst.reserve(FRAME_HEADER_BYTES + payload_bytes);
    dst.push(msg_type.to_u8());
    dst.extend_from_slice(&seq_and_frag.to_le_bytes());
    dst.extend_from_slice(&payload_bit_len.to_le_bytes());
    dst.extend_from_slice(&payload[..payload_bytes]);
    Ok(())
}

/// Zero-copy all-or-nothing datagram frame decoder invoking `f` for each non-ignored frame.
///
/// Validates all frame headers and lengths in a zero-allocation first pass before invoking
/// `f`, matching [`decode_datagram`]'s all-or-nothing rejection on truncated/invalid datagrams.
pub fn for_each_datagram_frame<'a>(
    bytes: &'a [u8],
    mut f: impl FnMut(LidgrenFrameRef<'a>),
) -> Result<()> {
    // Pass 1: validate all frame headers and payload bounds (zero allocation).
    let mut offset = 0usize;
    while offset < bytes.len() {
        if bytes.len() - offset < FRAME_HEADER_BYTES {
            bail!(
                "truncated Lidgren frame header at offset {}: {} bytes remaining",
                offset,
                bytes.len() - offset
            );
        }
        let _ = NetMessageType::from_u8(bytes[offset])?;
        let payload_bit_len = u16::from_le_bytes([bytes[offset + 3], bytes[offset + 4]]);
        let payload_byte_len = (payload_bit_len as usize).div_ceil(8);
        let payload_end = offset + FRAME_HEADER_BYTES + payload_byte_len;
        if payload_end > bytes.len() {
            bail!(
                "truncated Lidgren frame payload at offset {}: need {} bytes ({} bits), only {} bytes left",
                offset,
                payload_byte_len,
                payload_bit_len,
                bytes.len() - (offset + FRAME_HEADER_BYTES)
            );
        }
        offset = payload_end;
    }

    // Pass 2: dispatch borrowed frame slices.
    offset = 0;
    while offset < bytes.len() {
        let msg_type = NetMessageType::from_u8(bytes[offset])?;
        let seq_and_frag = u16::from_le_bytes([bytes[offset + 1], bytes[offset + 2]]);
        let is_fragment = (seq_and_frag & 1) != 0;
        let seq = seq_and_frag >> 1;
        let payload_bit_len = u16::from_le_bytes([bytes[offset + 3], bytes[offset + 4]]);
        let payload_byte_len = (payload_bit_len as usize).div_ceil(8);
        let payload_start = offset + FRAME_HEADER_BYTES;
        let payload_end = payload_start + payload_byte_len;
        if !matches!(msg_type, NetMessageType::OtherLibrary(_)) {
            f(LidgrenFrameRef {
                msg_type,
                is_fragment,
                seq,
                payload_bit_len,
                payload: &bytes[payload_start..payload_end],
            });
        }
        offset = payload_end;
    }

    Ok(())
}

/// Decode all concatenated `LidgrenFrame`s from a single incoming UDP datagram.
pub fn decode_datagram(bytes: &[u8]) -> Result<Vec<LidgrenFrame>> {
    let mut frames = Vec::new();
    for_each_datagram_frame(bytes, |fr| {
        frames.push(LidgrenFrame {
            msg_type: fr.msg_type,
            is_fragment: fr.is_fragment,
            seq: fr.seq,
            payload_bit_len: fr.payload_bit_len,
            payload: fr.payload.to_vec(),
        });
    })?;
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_type_byte_mapping_matches_lidgren() {
        assert_eq!(NetMessageType::Unconnected.to_u8(), 0);
        assert_eq!(NetMessageType::UserUnreliable.to_u8(), 1);
        assert_eq!(NetMessageType::UserSequenced(0).to_u8(), 2);
        assert_eq!(NetMessageType::UserSequenced(31).to_u8(), 33);
        assert_eq!(NetMessageType::UserReliableUnordered.to_u8(), 34);
        assert_eq!(NetMessageType::UserReliableSequenced(0).to_u8(), 35);
        assert_eq!(NetMessageType::UserReliableSequenced(31).to_u8(), 66);
        assert_eq!(NetMessageType::UserReliableOrdered(0).to_u8(), 67);
        assert_eq!(NetMessageType::UserReliableOrdered(31).to_u8(), 98);
        assert_eq!(NetMessageType::Ping.to_u8(), 129);
        assert_eq!(NetMessageType::Pong.to_u8(), 130);
        assert_eq!(NetMessageType::Connect.to_u8(), 131);
        assert_eq!(NetMessageType::ConnectResponse.to_u8(), 132);
        assert_eq!(NetMessageType::ConnectionEstablished.to_u8(), 133);
        assert_eq!(NetMessageType::Acknowledge.to_u8(), 134);
        assert_eq!(NetMessageType::Disconnect.to_u8(), 135);
        assert_eq!(NetMessageType::ExpandMtuRequest.to_u8(), 140);
        assert_eq!(NetMessageType::ExpandMtuSuccess.to_u8(), 141);

        for raw in 0u8..=255 {
            if let Ok(mt) = NetMessageType::from_u8(raw) {
                assert_eq!(mt.to_u8(), raw);
            }
        }
    }

    #[test]
    fn multi_frame_datagram_roundtrip_and_bit_precision() {
        let f1 = LidgrenFrame::new(
            NetMessageType::UserReliableOrdered(3),
            false,
            513,
            13,
            vec![0xAB, 0x1F],
        )
        .unwrap();
        let f2 = LidgrenFrame::new(
            NetMessageType::UserReliableUnordered,
            true,
            1023,
            24,
            vec![1, 2, 3],
        )
        .unwrap();
        let f3 = LidgrenFrame::from_bytes(NetMessageType::Ping, 0, vec![7]).unwrap();

        let datagrams = encode_datagrams(&[f1.clone(), f2.clone(), f3.clone()], 700).unwrap();
        assert_eq!(datagrams.len(), 1);

        // Verify exact 5-byte wire header of f1
        let d = &datagrams[0];
        assert_eq!(d[0], 70); // UserReliableOrdered(3) = 67 + 3
        assert_eq!(u16::from_le_bytes([d[1], d[2]]), 513 << 1);
        assert_eq!(u16::from_le_bytes([d[3], d[4]]), 13);

        let decoded = decode_datagram(d).unwrap();
        assert_eq!(decoded, vec![f1, f2, f3]);
    }

    #[test]
    fn datagram_packer_splits_across_mtu() {
        let frames: Vec<LidgrenFrame> = (0..10)
            .map(|i| {
                LidgrenFrame::from_bytes(NetMessageType::UserReliableOrdered(0), i, vec![0xCC; 100])
                    .unwrap()
            })
            .collect();
        let datagrams = encode_datagrams(&frames, 350).unwrap();
        assert!(datagrams.len() >= 3);
        let mut unpacked = Vec::new();
        for d in &datagrams {
            assert!(d.len() <= 350);
            unpacked.extend(decode_datagram(d).unwrap());
        }
        assert_eq!(unpacked, frames);
    }

    #[test]
    fn relative_sequence_wraparound() {
        assert_eq!(relative_sequence_number(0, 0), 0);
        assert_eq!(relative_sequence_number(1, 0), 1);
        assert_eq!(relative_sequence_number(1023, 0), -1);
        assert_eq!(relative_sequence_number(0, 1023), 1);
        assert_eq!(relative_sequence_number(5, 1020), 9);
        assert_eq!(relative_sequence_number(1020, 5), -9);
    }

    #[test]
    fn benign_unknown_library_frames_are_skipped_without_aborting_datagram() {
        for raw in [128u8, 136, 137, 138, 139, 142, 143] {
            let unknown = LidgrenFrame::from_bytes(
                NetMessageType::from_u8(raw).unwrap(),
                0,
                vec![0xAA, 0xBB, 0xCC],
            )
            .unwrap();
            let trailing =
                LidgrenFrame::from_bytes(NetMessageType::Ping, 0, vec![99]).unwrap();
            let dgrams = encode_datagrams(&[unknown, trailing.clone()], 700).unwrap();
            assert_eq!(dgrams.len(), 1);
            let decoded = decode_datagram(&dgrams[0]).unwrap();
            assert_eq!(decoded, vec![trailing]);
        }
    }
}
