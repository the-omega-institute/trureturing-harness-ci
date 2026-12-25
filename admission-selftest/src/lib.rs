mod filemap;
mod formal_route;
mod policy;
mod selftest;
mod selftest_governance;
mod selftest_governance_policy;
mod selftest_namespace;

use sha2::{Digest, Sha256};

pub use selftest::run;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub use selftest_governance::package::package;
