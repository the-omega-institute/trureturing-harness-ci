//! Read the selected logical files in the original enumeration order.
use crate::policy;
use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

/// One member of the complete authenticated enumeration. The physical path
/// may be content-addressed and need not have the logical extension.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    pub relative_path: &'a str,
    pub full_path: &'a Path,
}

#[derive(Debug)]
pub struct Source<'a> {
    pub path: &'a str,
    pub text: String,
}

impl Source<'_> {
    pub fn is_production(&self) -> bool {
        policy::production(self.path.as_bytes())
    }
}

/// Reproduce the plain text, BOM-aware reader used by architecture-policy.
/// File.ReadAllText replaces ill-formed sequences.
fn decode(raw: Vec<u8>) -> String {
    match raw.as_slice() {
        [255, 254, 0, 0, body @ ..] | [0, 0, 254, 255, body @ ..] => {
            let word = if raw[0] == 255 {
                u32::from_le_bytes
            } else {
                u32::from_be_bytes
            };
            body.chunks(4)
                .map(|bytes| {
                    bytes
                        .try_into()
                        .ok()
                        .map(word)
                        .and_then(char::from_u32)
                        .unwrap_or(char::REPLACEMENT_CHARACTER)
                })
                .collect()
        }
        [255, 254, body @ ..] | [254, 255, body @ ..] => {
            let word = if raw[0] == 255 {
                u16::from_le_bytes
            } else {
                u16::from_be_bytes
            };
            let units = body
                .chunks(2)
                .map(|bytes| bytes.try_into().map(word).unwrap_or(0xfffd));
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        [239, 187, 191, body @ ..] => String::from_utf8_lossy(body).into_owned(),
        _ => String::from_utf8(raw)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
    }
}

// A tracked name can designate a FIFO. Never block waiting for its writer,
// even if the entry changes between the metadata check and open.
fn read_source(path: &Path) -> io::Result<Vec<u8>> {
    let regular = |m: fs::Metadata| {
        if m.is_file() {
            Ok(())
        } else {
            Err(io::Error::other("expected a regular source file"))
        }
    };
    regular(fs::metadata(path)?)?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    regular(file.metadata()?)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn read<'a>(files: &[File<'a>]) -> Result<Vec<Source<'a>>, String> {
    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    for file in files {
        let path = file.relative_path;
        if !policy::selected(path.as_bytes()) {
            continue;
        }
        if !seen.insert(path) {
            return Err(format!("duplicate selected source: {path}"));
        }
        let bytes = read_source(file.full_path)
            .map_err(|error| format!("{path} ({}): {error}", file.full_path.display()))?;
        sources.push(Source {
            path,
            text: decode(bytes),
        });
    }
    Ok(sources)
}
