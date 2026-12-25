//! Configuration, the Incus client, the plan/apply engine behind `devbox up`, `down`, `status`
//! and `doctor`, the host commands as a person runs them ([`commands`]), the questions they ask
//! ([`ask`]) and the terminal they are shown on ([`ui`]), built to be embedded by other Rust
//! programs.

/// This library's version, as an embedder carries it ("1.0.0"): named when the gateway and a
/// command that embeds it do not understand each other.
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod agents;
pub mod archive;
pub mod ask;
pub mod base64;
pub mod commands;
pub mod config;
pub mod dotfiles;
pub mod fake;
pub mod firewall;
pub mod github;
pub mod help;
pub mod incus;
pub mod kept;
pub mod kits;
pub mod metrics;
pub mod ntfy;
pub mod password;
pub mod pool;
pub mod render;
pub mod router;
pub mod secret;
pub mod sessions;
pub mod setup;
pub mod sha256;
pub mod system;
pub mod talk;
pub mod time;
pub mod tools;
pub mod ui;
pub mod zone;
