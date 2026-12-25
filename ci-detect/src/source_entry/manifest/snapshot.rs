//! The final current-check pass works exclusively from the original snapshot.
//! Missing inputs are diagnosed in enumeration order, before sorting read files.
use super::{Policy, Result, Snapshot, decisions, ordered, ordinal};
use crate::{gid::semantic_path, policy, report_sources::sha256_hex};

impl Policy {
    pub(in crate::source_entry) fn snapshot_bytes(&self, snapshot: &Snapshot) -> Result<Vec<u8>> {
        let mut entries = Vec::new();
        for (path, file) in &snapshot.files {
            match decisions::snapshot_input(file.body.is_some(), semantic_path::historical(path)) {
                0 => (),
                1 => entries.push((path.as_str(), file.bytes())),
                _ => return Err(format!("Required admission input was not read: {path}.")),
            }
        }
        entries.sort_by(|a, b| ordinal(a.0, b.0));
        let hash = sha256_hex(&self.map.canonical);
        if !policy::release_hex(hash.as_bytes(), true)
            || !ordered(entries.iter().map(|row| row.0), false)
        {
            return Err("Canonical snapshot writer received noncanonical input.".into());
        }
        let mut text = format!(
            "schema_version: 3\ninput_scope: admission-inputs\nfilemap_sha256: {hash}\nfiles:\n"
        );
        for (path, bytes) in entries {
            text.push_str("  - path_utf8_hex: ");
            for byte in path.bytes() {
                let (hi, lo) = decisions::hex_pair(byte);
                text.push(char::from(hi));
                text.push(char::from(lo));
            }
            text.push_str(&format!(
                "\n    length: {}\n    sha256: {}\n",
                bytes.len(),
                sha256_hex(bytes)
            ));
        }
        Ok(text.into_bytes())
    }
}
