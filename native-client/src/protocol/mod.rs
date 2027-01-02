pub mod address;
pub mod binary;
pub mod byond_account;
pub mod byond_native;
pub mod deflate;
pub mod delta;
pub mod desktop_sso;
pub mod directory;
pub mod http;
pub mod identity;
pub mod os_protocol;
pub mod prediction;
pub mod types;
pub mod ws;

pub use address::{
    ParsedAddress, ServerEndpoint, WsConnectOptions, lookup_loopback_bridge_token, parse_address,
    register_loopback_bridge_token, unregister_loopback_bridge_token,
};
pub use byond_account::{
    ByondAccountPublicStatus, ByondAccountStdin, StoredByondAccount,
    default_byond_account_path, default_byond_ad_cooldown_path, delete_byond_account,
    delete_default_byond_account, load_byond_account, load_default_byond_account, now_unix_ms,
    save_byond_account, save_default_byond_account,
};
pub use binary::{
    DMRB_FLAG_COMPRESSED_DEFLATE, DMRB_FLAG_DEFLATE, DMRB_FLAG_DELTA, DMRB_FLAG_FULL,
    DMRB_FLAG_HAS_CLOCK, DMRB_FLAG_HAS_EXTRAS, DMRB_FLAG_HAS_EYE, DMRB_FLAG_HAS_ORDER_RUNS,
    DMRB_FLAG_HAS_POSES, DMRB_FLAG_HAS_SCREEN, DMRB_FLAG_HAS_SIGHT, DMRB_FLAG_HAS_STRING_TABLE,
    DMRB_FLAG_PIPELINE, DMRB_FLAG_RESET_CACHE, DMRB_HEADER_LEN, DMRB_MAGIC, DMRB_VERSION,
    DmrbAppRef, DmrbAppSlotDef, DmrbAtomSpec, DmrbFrameSpec, DmrbHeader, DmrbLayerRef,
    DmrbOrderSpec, DmrbScreenSpec, decode_dmrb_frame, decode_dmrb_frame_shared, dmrb_inflated_len,
    encode_dmrb_frame,
    encode_dmrb_frame_with_meta, is_dmrb_frame, peek_dmrb_header, read_sleb128, read_uleb128,
    write_sleb128, write_uleb128,
};
pub use byond_native::{
    ByondFrame, ByondHandshakeReply, ByondHandshakeRequest, ByondNativeSession, ByondSessionState,
    ByondStatusProbe, ByondTopicResult, decode_client_frame, decode_topic_response,
    derive_login_key, encode_client_frame, encode_topic_request, encode_topic_response,
    encode_unsequenced_frame, next_sequence, probe_byond_status, read_frame_header,
    read_server_frame, read_topic_frame, runsub_decrypt, runsub_encrypt, send_topic_query,
};
pub use deflate::{DeflateError, SyncDeflateDecoder, SyncDeflateEncoder};
pub use delta::{DecodedView, DeltaError, ViewAppearances, apply_poses, apply_rows, expand_order};
pub use directory::{
    BANNER_FETCH_TIMEOUT, DIRECTORY_MIRROR_TIMEOUT, DirectoryMirrorEntry, DirectoryResponse,
    DirectoryServerEntry, MAX_BANNER_BYTES, MAX_DIRECTORY_BYTES, fetch_byond_hub_directory,
    fetch_directory_with_fallback, fetch_server_banner_bytes, mirror_display_host,
    normalize_directory_mirror_url, parse_directory_json, validate_http_url,
};
pub use http::{
    AssetHttpError, AuthConfig, AuthSession, AuthSsoConfig, HttpClient, IconMeta,
    PassportHubConfig, PubkeyChallenge, ServerStatus,
};
pub use identity::{
    LocalIdentity, TOFU_DOMAIN_V1, decode_hex, encode_hex, normalize_ckey, tofu_challenge_message,
    verify_tofu_signature,
};
pub use os_protocol::{
    register_os_protocol_handler, render_linux_desktop_entry, resolve_launcher_exec_path,
    windows_reg_commands,
};
pub use prediction::{
    PendingMoveInput, PredictionEngine, PredictionStats, SNAP_TELEPORT_TILES, TILE_SIZE_PX,
    TileWalkability, delta_to_dir, dir_to_delta,
};
pub use types::*;
pub use ws::{
    SessionCommand, SessionEvent, ViewportMetrics, WsHandle, answer_winget, answer_winget_single,
    answer_winget_with_skin, build_ws_url, clear_all_dmrb_fallbacks, clear_dmrb_fallback_for,
    spawn_session, spawn_session_with_binary_opt_in,
};
