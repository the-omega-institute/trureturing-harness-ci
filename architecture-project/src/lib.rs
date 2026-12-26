//! Native architecture checks, source selection and optional result export.
pub mod execution;
pub mod filter;
pub mod native;
pub mod platform;
pub mod policy;
mod sources;
pub use sources::{RegisteredSources, registered_sources};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
