//! Read the authenticated, rewound release stream without extracting members.
use super::Result;
use crate::{git_release, policy};
use flate2::read::MultiGzDecoder;
use indexmap::IndexMap;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    sync::Arc,
};
use tar::{EntryType, Header};

const SHORT: &str = "Unable to read beyond the end of the stream.";
const NUMBER: &str = "Unable to parse number.";
const OVERFLOW: &str = "Arithmetic operation resulted in an overflow.";
const COMPRESSION: &str =
    "The archive entry was compressed using an unsupported compression method.";
const BLOCK: usize = 512;

#[derive(Debug)]
pub(super) struct Member {
    pub(super) mode: &'static str,
    pub(super) body: Arc<[u8]>,
    pub(super) hash: [u8; 32],
}

impl Member {
    pub(super) fn matches(&self, kind: u32, body: Option<&[u8]>, observed: Option<&[u8]>) -> bool {
        let mode = if kind == 5 { "100755" } else { "100644" };
        policy::release_matches(
            matches!(kind, 4 | 5),
            self.mode == mode,
            body.map(|bytes| bytes == self.body.as_ref()),
            observed.map(|hash| hash == self.hash),
        )
    }
}

fn stream_error(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => SHORT.into(),
        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => COMPRESSION.into(),
        _ => error.to_string(),
    }
}

fn payload(reader: &mut impl Read, size: u64) -> Result<Vec<u8>> {
    let length = i32::try_from(size).map_err(|_| OVERFLOW)? as usize;
    // Grow only with bytes actually received, even for a truncated large entry.
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    while bytes.len() < length {
        let n = chunk.len().min(length - bytes.len());
        reader.read_exact(&mut chunk[..n]).map_err(stream_error)?;
        bytes.extend_from_slice(&chunk[..n]);
    }
    Ok(bytes)
}

fn number<T: Default>(field: &[u8], value: io::Result<T>) -> Result<T> {
    if field.iter().all(|&c| c == 0 || c == b' ') {
        Ok(T::default())
    } else {
        value.map_err(|_| NUMBER.into())
    }
}

#[derive(Default)]
struct Extended {
    name: Option<String>,
    size: Option<u64>,
}

impl Extended {
    fn pax(&mut self, bytes: &[u8]) -> Result<()> {
        for item in tar::PaxExtensions::new(bytes) {
            let item = item.map_err(|error| error.to_string())?;
            match item.key_bytes() {
                b"path" => {
                    self.name = Some(String::from_utf8_lossy(item.value_bytes()).into_owned())
                }
                b"size" => {
                    let value = item.value().map_err(|_| NUMBER)?;
                    self.size = Some(value.parse().map_err(|_| NUMBER)?);
                }
                _ => (),
            }
        }
        Ok(())
    }
}

fn read_member(
    reader: &mut impl Read,
    files: &mut IndexMap<String, Member>,
    header: &Header,
    name: Option<String>,
    size: u64,
    mode: u32,
) -> Result<()> {
    let kind = header.entry_type();
    if kind == EntryType::Directory {
        if io::copy(&mut reader.take(size), &mut io::sink()).map_err(stream_error)? != size {
            return Err(SHORT.into());
        }
        return Ok(());
    }
    let path = name.unwrap_or_else(|| String::from_utf8_lossy(&header.path_bytes()).into_owned());
    let mode = match policy::release_member(
        kind == EntryType::Regular,
        git_release::tool(&path),
        git_release::valid(&path),
        mode & 0o100 != 0,
    ) {
        1 => "100644",
        2 => "100755",
        _ => return Err(format!("invalid tools release member: {path}")),
    };
    let body = payload(reader, size)?;
    let hash = Sha256::digest(&body).into();
    // Dictionary.Add follows the exact read and hash, before the next padding.
    if files.contains_key(&path) {
        return Err(format!(
            "An item with the same key has already been added. Key: {path}"
        ));
    }
    files.insert(
        path,
        Member {
            mode,
            body: body.into(),
            hash,
        },
    );
    Ok(())
}

pub(super) fn parse(mut input: impl Read) -> Result<IndexMap<String, Member>> {
    let mut magic = [0; 2];
    input.read_exact(&mut magic).map_err(stream_error)?;
    if magic != [0x1f, 0x8b] {
        return Err(COMPRESSION.into());
    }
    let mut reader = MultiGzDecoder::new(magic.as_slice().chain(input));
    let mut files = IndexMap::new();
    let mut extended = Extended::default();
    loop {
        // TarReader treats the checksum as an end marker. Authentication
        // covers the compressed stream before this function is called.
        let mut header = Header::new_old();
        reader
            .read_exact(header.as_mut_bytes())
            .map_err(stream_error)?;
        let raw = header.as_old();
        if number(&raw.cksum, header.cksum())? == 0 {
            break;
        }
        let mode = number(&raw.mode, header.mode())?;
        number(&raw.uid, header.uid())?;
        number(&raw.gid, header.gid())?;
        let mut size = number(&raw.size, header.entry_size())?;
        number(&raw.mtime, header.mtime())?;
        match header.entry_type() {
            EntryType::XHeader => extended.pax(&payload(&mut reader, size)?)?,
            EntryType::GNULongName => {
                let bytes = payload(&mut reader, size)?;
                let name = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
                extended.name = Some(String::from_utf8_lossy(name).into_owned());
            }
            EntryType::GNULongLink => {
                payload(&mut reader, size)?;
            }
            _ => {
                let attrs = std::mem::take(&mut extended);
                size = attrs.size.unwrap_or(size);
                read_member(&mut reader, &mut files, &header, attrs.name, size, mode)?;
            }
        }
        let padding = ((BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64) as usize;
        reader
            .read_exact(&mut [0; BLOCK][..padding])
            .map_err(stream_error)?;
    }
    if files.is_empty() {
        return Err("empty tools release".into());
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
