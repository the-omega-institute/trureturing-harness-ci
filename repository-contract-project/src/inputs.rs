//! The only installed reference is a canonical map of UTF-8 text.
//! Neither the handler implementation nor a source archive is installed.
use crate::policy::{self, Encoding};
use rustix::fs::{Mode, OFlags, open};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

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

// Follow valid aliases. As in admission-check-fast, check the descriptor
// after a nonblocking open so that a FIFO never requires a writer.
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
    let mut file = File::from(open(path, flags, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn read_text(path: &Path) -> io::Result<String> {
    read_file(path)
        .map(|bytes| decode(&bytes))
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}

// Adapted from compile-proof. Remove one signature at the byte boundary.
fn decode(bytes: &[u8]) -> String {
    let encoding = policy::encoding(bytes);
    match encoding {
        Encoding::Utf32Be | Encoding::Utf32Le => bytes[4..]
            .chunks(4)
            .map(|chunk| {
                let Ok(unit) = chunk.try_into() else {
                    return char::REPLACEMENT_CHARACTER;
                };
                let code = if matches!(encoding, Encoding::Utf32Be) {
                    u32::from_be_bytes(unit)
                } else {
                    u32::from_le_bytes(unit)
                };
                char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
            })
            .collect(),
        Encoding::Utf16Be | Encoding::Utf16Le => {
            let (units, remainder) = bytes[2..].as_chunks::<2>();
            let mut text = String::from_utf16_lossy(
                &units
                    .iter()
                    .map(|&unit| {
                        if matches!(encoding, Encoding::Utf16Be) {
                            u16::from_be_bytes(unit)
                        } else {
                            u16::from_le_bytes(unit)
                        }
                    })
                    .collect::<Vec<_>>(),
            );
            if !remainder.is_empty() {
                text.push(char::REPLACEMENT_CHARACTER);
            }
            text
        }
        Encoding::Utf8Bom => String::from_utf8_lossy(&bytes[3..]).into_owned(),
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn malformed_units_do_not_drop_neighbors_or_move_rows() {
        for data in [
            &[0xff, 0xfe, 0, 0xd8, 10, 0, 1][..],
            &[0xfe, 0xff, 0xd8, 0, 0, 10, 1][..],
            &[0xff, 0xfe, 0, 0, 0, 0, 17, 0, 10, 0, 0, 0, 1][..],
            &[0, 0, 0xfe, 0xff, 0, 17, 0, 0, 0, 0, 0, 10, 1][..],
            &[0xff, 10, 0xff][..],
        ] {
            assert_eq!(decode(data), "\u{fffd}\n\u{fffd}");
        }
        assert_eq!(decode(b""), "");
        assert_eq!(decode(&[255, 254]), "");
        assert_eq!(decode(&[255, 254, 0]), "\u{fffd}");
    }
}
