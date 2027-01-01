//! Clean-room pure-Rust SS14 / OpenDream wire protocol server for DMRun (MIT).
//!
//! Enables official Space Station 14 Launcher players (running a static MIT
//! `OpenDreamClient` content package downloaded by the launcher onto the
//! matching RobustToolbox runtime) to join unmodified DMRun SS13 worlds with
//! zero `.NET` runtime and zero GPL-3.0 code on the server.

pub mod bitbuf;
pub mod crypto;
pub mod http;
pub mod hub;
pub mod lidgren;
pub mod netser;
pub mod opendream;
pub mod robust;
pub mod schema;
pub mod server;

/// Embedded deterministic OpenDream 299.2.2 wire schema (NetMessages,
/// NetSerializer TypeIDs, ComponentFactory NetIDs, and core type layouts).
pub const OPENDREAM_SCHEMA_299_2_2_JSON: &str =
    include_str!("../../../tools/ss14-client-pack/schema/opendream_299.2.2.json");
