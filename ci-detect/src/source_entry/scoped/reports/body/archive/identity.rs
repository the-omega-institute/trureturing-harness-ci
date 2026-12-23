use super::{Archive, INVALID, MaterialFault, ReadError, Result, entry_name, lean_report};
use crate::{gate_authority::Canonical, source_entry::scoped::Declaration};
use lean_report::Integrity;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{io::Read, sync::Arc};

const DOMAIN: &[u8] = b"trureturing:statement:v1\0";
const BLOCK: usize = 64 * 1024;

fn finish(hash: Sha256) -> String {
    let mut address = String::from("sha256:");
    for byte in hash.finalize() {
        use std::fmt::Write;
        write!(&mut address, "{byte:02x}").expect("writing a String");
    }
    address
}

fn encoding(address: &str) -> String {
    format!("Lean statement material is not strict UTF-8 for {address}.")
}

fn mismatch(address: &str, actual: &str) -> String {
    format!("Lean statement material hash mismatch for {address}: actual {actual}.")
}

fn entry(archive: &Archive, address: &str) -> Result<(String, i32)> {
    let name = entry_name(address);
    let length = archive
        .length(&name)
        .ok_or_else(|| format!("Lean statement material is missing for {address}."))?
        as i64;
    if length > i64::from(i32::MAX) {
        return Err(format!(
            "Lean statement material is too large for {address}."
        ));
    }
    // ZipArchive exposes a signed Int64, then ReadCore and AppendScopedMaterial
    // cast to Int32. A malformed ZIP64 size can be negative.
    Ok((name, length as i32))
}

pub(super) fn read(
    archive: &mut Archive,
    address: &str,
) -> std::result::Result<Arc<str>, ReadError> {
    let (name, length) = entry(archive, address)?;
    let size =
        usize::try_from(length).map_err(|_| "Arithmetic operation resulted in an overflow.")?;
    let mut reader = archive.open_reader(&name, Some(size))?;
    let mut bytes = Vec::new();
    // Demand reads complete before decoding. Grow only with actual input,
    // including on a short read advertising Int32.MaxValue.
    reader
        .by_ref()
        .take(size as u64)
        .read_to_end(&mut bytes)
        .map_err(ReadError::from)?;
    if bytes.len() != size {
        return Err(ReadError(
            MaterialFault::ShortRead,
            "Unable to read beyond the end of the stream.".into(),
        ));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| encoding(address))?;
    let actual = finish(Sha256::new_with_prefix(DOMAIN).chain_update(&bytes));
    if actual != address {
        return Err(mismatch(address, &actual).into());
    }
    Ok(Arc::from(text))
}

#[derive(Serialize)]
struct Statement<'a> {
    declaration_name_key: &'a str,
    kind: &'a str,
    module_path: &'a str,
    schema: &'static str,
    statement_material: &'static str,
}

pub(super) struct Buffer {
    bytes: Vec<u8>,
    escaped: Vec<u8>,
}

impl Buffer {
    pub(super) fn new() -> Self {
        // At most three bytes of an incomplete scalar precede the next block.
        Self {
            bytes: vec![0; BLOCK + 3],
            escaped: Vec::new(),
        }
    }

    fn canonical(&mut self, value: impl Serialize) -> Result<&[u8]> {
        self.escaped.clear();
        value
            .serialize(&mut serde_json::Serializer::with_formatter(
                &mut self.escaped,
                Canonical,
            ))
            .map_err(|e| e.to_string())?;
        Ok(&self.escaped)
    }

    pub(super) fn verify(
        &mut self,
        archive: &mut Archive,
        path: &str,
        d: &Declaration,
    ) -> Result<()> {
        let address = &d.type_sha256;
        let (name, length) = entry(archive, address)?;
        let mut reader = archive.reader(&name)?;
        let prefix = self
            .canonical(Statement {
                declaration_name_key: &d.name_key,
                kind: &d.kind,
                module_path: path,
                schema: "declaration-statement-v1",
                statement_material: "",
            })?
            .strip_suffix(b"\"}")
            .ok_or(INVALID)?;
        let mut statement = Sha256::new_with_prefix(DOMAIN).chain_update(prefix);
        let mut raw = Sha256::new_with_prefix(DOMAIN);
        let mut remaining = length.max(0) as usize;
        let mut carry = 0;
        while remaining > 0 {
            let count = remaining.min(BLOCK);
            let end = carry + count;
            let next = &mut self.bytes[carry..end];
            reader.read_exact(next).map_err(|e| e.to_string())?;
            raw.update(next);
            remaining -= count;
            let valid = match std::str::from_utf8(&self.bytes[..end]) {
                Ok(text) => text,
                Err(e) if e.error_len().is_none() && remaining > 0 => {
                    std::str::from_utf8(&self.bytes[..e.valid_up_to()])
                        .map_err(|_| encoding(address))?
                }
                Err(_) => return Err(encoding(address)),
            };
            let used = valid.len();
            self.escaped.clear();
            valid
                .serialize(&mut serde_json::Serializer::with_formatter(
                    &mut self.escaped,
                    Canonical,
                ))
                .map_err(|e| e.to_string())?;
            statement.update(&self.escaped[1..self.escaped.len() - 1]);
            carry = end - used;
            self.bytes.copy_within(used..end, 0);
        }
        let actual = finish(raw);
        let id = finish(statement.chain_update(b"\"}\n"));
        match lean_report::integrity(actual == *address, id == d.statement_id) {
            Integrity::WrongType => Err(mismatch(address, &actual)),
            Integrity::WrongStatement => Err(format!(
                "Scoped Lean report statement identity does not match material: {path}:{}.",
                d.name
            )),
            Integrity::Valid => Ok(()),
        }
    }
}
