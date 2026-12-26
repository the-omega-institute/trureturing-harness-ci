//! The only installed reference is a canonical map of UTF-8 text.
//! Neither the handler implementation nor a source archive is installed.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io};

pub const HANDLERS: &str = "tools/StrataLint.Cli/Commands/CliApplication.cs";
pub type Inputs = BTreeMap<String, String>;
pub const DIGEST: &str = "197c52b1451b05780edd883a49144d4eebf655da8816e7bad78c0db352ac2204";

pub fn check(bytes: &[u8]) -> io::Result<()> {
    if digest(bytes) != DIGEST {
        return Err(io::Error::other("invalid repository caller inputs"));
    }
    Ok(())
}
pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
