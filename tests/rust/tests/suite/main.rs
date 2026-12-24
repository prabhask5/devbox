//! Every Rust test of devbox in one binary: one link of devbox-core and devbox-cli instead of one
//! per file (42 of them, several GB in CI's target directory). Each file is a module; a new one
//! gets a line here.

mod agents;
mod alerts;
mod busy;
mod cli_scaffold;
mod commands;
mod config;
mod config_property;
mod context;
mod docker_proxy;
mod dotfiles_check;
mod drive;
mod elevate;
mod embedding;
mod host_shell;
mod host_units;
mod incus;
mod kits;
mod maintain;
mod metrics;
mod pair;
mod password;
mod pool;
mod resize;
mod schema_formats;
mod secret;
mod secrets_sweep;
mod sessions;
mod setup;
mod sleep;
mod ssh_connect;
mod sync_clone;
mod sync_dotfiles;
mod sync_matrix;
mod sync_output;
mod sync_property;
mod sync_system;
mod talk;
mod tools;
mod ui;
mod update;
mod vm_bundle;
mod vm_status;
mod wake;
mod zone;
