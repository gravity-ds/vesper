pub mod client;
pub mod discovery;
pub mod models;
pub mod socket;

pub use client::JellyfinClient;
pub use discovery::{
    discover_local, discover_local_detailed, DiscoveredServer, DiscoveryDiagnostics,
    DiscoveryInterfaceReport, DiscoveryOutcome,
};
pub use models::*;
pub use socket::{JellyfinSocket, SocketMessage};

pub use vesper_core::CLIENT_NAME;
