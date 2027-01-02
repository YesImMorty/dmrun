//! Clean-room pure-Rust Lidgren Network Gen3 UDP transport layer for RobustToolbox.

pub mod fragment;
pub mod packet;
pub mod peer;

pub use fragment::{
    fragment_payload, needs_fragmentation, next_fragment_group_id, EncodedFragment,
    FragmentReassembler, ReassembledMessage, DEFAULT_FRAGMENT_TTL, DEFAULT_IPV4_MTU,
    DEFAULT_IPV6_MTU, DEFAULT_MAX_PENDING_BYTES, DEFAULT_MAX_PENDING_GROUPS,
    DEFAULT_MAX_SERVER_PENDING_FRAGMENT_BYTES, MAX_FRAGMENTED_BITS, MAX_FRAGMENTED_BYTES,
    MAX_FRAGMENT_CHUNK_BYTES, MAX_FRAGMENT_GROUP_ID, MAX_INCOMING_FRAGMENTED_BITS,
    MAX_INCOMING_FRAGMENTED_BYTES, MIN_MULTI_CHUNK_BYTE_SIZE,
};
pub use packet::{
    decode_datagram, encode_datagrams, relative_sequence_number, LidgrenFrame, NetDeliveryMethod,
    NetMessageType, FRAME_HEADER_BYTES, NUM_CHANNELS, NUM_SEQUENCE_NUMBERS,
};
pub use peer::{
    encode_connect_frame, encode_connect_response_frame, encode_connection_established_frame,
    encode_disconnect_frame, encode_pong_frame, LidgrenConfig, LidgrenEvent, LidgrenPeer,
    LidgrenServer, PeerId, DEFAULT_APP_ID, DEFAULT_CONNECTION_TIMEOUT, DEFAULT_HANDSHAKE_TIMEOUT,
    DEFAULT_PING_INTERVAL, RELIABLE_WINDOW_SIZE,
};
