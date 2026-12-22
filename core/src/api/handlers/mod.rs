//! Transport-agnostic API logic. Every handler takes `&App` plus typed inputs
//! and returns typed outputs — the Tauri commands and the HTTP routes are thin
//! wrappers over these.
//!
//! One module per area; everything public is re-exported here, so callers just
//! say `handlers::list_jobs`.

mod access;
mod agents;
mod benchmarks;
mod datasets;
mod discovery;
mod downloads;
mod jobs;
mod models;
mod personas;
mod runtimes;
mod sessions;
mod storage;
mod stories;
mod system;
mod training;

pub use access::*;
pub use agents::*;
pub use benchmarks::*;
pub use datasets::*;
pub use discovery::*;
pub use downloads::*;
pub use jobs::*;
pub use models::*;
pub use personas::*;
pub use runtimes::*;
pub use sessions::*;
pub use storage::*;
pub use stories::*;
pub use system::*;
pub use training::*;

#[cfg(test)]
mod tests;
