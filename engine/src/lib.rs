//! Tributary download engine: segmented, multi-route, resumable downloads.
pub mod bridge;
mod manager;
mod media;
pub mod model;
mod routes;
mod store;
mod transfer;
pub mod util;

pub use manager::Manager;
pub use model::*;
