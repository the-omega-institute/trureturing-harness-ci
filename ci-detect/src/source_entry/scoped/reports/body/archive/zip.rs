//! StatementMaterialArchive.Load and ZipArchiveEntry.Open. The central
//! directory and each local stream refer to the same open file.
use super::super::super::capture::{SharedFile, file_exists};
use super::{MaterialFault, ReadError};
use crate::{
    policy::{lean_closure, lean_report},
    source_entry::changed,
};
mod deflate;
use indexmap::IndexMap;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const SHORT: &str = "Unable to read beyond the end of the stream.";
const LOCAL: &str = "A local file header is corrupt.";
const METHOD: &str = "The archive entry was compressed using an unsupported compression method.";
const SPLIT: &str = "Split or spanned archives are not supported.";

#[derive(Debug)]
pub(super) struct Archive {
    file: SharedFile,
    path: PathBuf,
    disk: u32,
    entries: IndexMap<String, Entry>,
}

#[derive(Debug)]
struct Entry {
    method: u16,
    disk: u32,
    length: u64,
    compressed: u64,
    offset: u64,
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

fn dword(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn qword(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

fn at<const N: usize>(file: &mut File, offset: u64) -> io::Result<[u8; N]> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; N];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

struct Directory {
    disk: u32,
    count: u64,
    offset: u64,
}

fn end_record(file: &mut File, size: u64) -> io::Result<u64> {
    // Search backwards over at most the EOCD and a maximum-length comment.
    // Include the three possible bytes across a window boundary.
    let start = size.saturating_sub(22 + u64::from(u16::MAX));
    let mut end = size;
    let mut buffer = [0; 4096];
    while end - start >= 4 {
        let window = start.max(end.saturating_sub(buffer.len() as u64));
        let bytes = &mut buffer[..(end - window) as usize];
        file.seek(SeekFrom::Start(window))?;
        file.read_exact(bytes)?;
        if let Some(i) = bytes.windows(4).rposition(|sig| sig == b"PK\x05\x06") {
            return Ok(window + i as u64);
        }
        end = window + 3;
    }
    Err(io::ErrorKind::InvalidData.into())
}

fn directory(file: &mut File, size: u64) -> io::Result<Directory> {
    let pos = end_record(file, size)?;
    let end = at::<22>(file, pos)?;
    let disk = word(&end, 4);
    let count = word(&end, 8);
    let offset = dword(&end, 16);
    if disk != word(&end, 6)
        || count != word(&end, 10)
        || u64::from(word(&end, 20)) > size - pos - 22
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Saturated fields can also be literal values without a ZIP64 locator.
    if (disk == u16::MAX || count == u16::MAX || offset == u32::MAX) && pos >= 20 {
        let locator = at::<20>(file, pos - 20)?;
        if &locator[..4] == b"PK\x06\x07" {
            let pos = qword(&locator, 8);
            if pos > size {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let end = at::<56>(file, pos)?;
            if &end[..4] != b"PK\x06\x06" || qword(&end, 24) != qword(&end, 32) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            return Ok(Directory {
                disk: dword(&end, 16),
                count: qword(&end, 32),
                offset: qword(&end, 48),
            });
        }
    }
    Ok(Directory {
        disk: disk.into(),
        count: count.into(),
        offset: offset.into(),
    })
}

impl Entry {
    fn central(header: &[u8], mut extra: &[u8]) -> Self {
        let mut entry = Self {
            method: word(header, 10),
            disk: word(header, 34).into(),
            length: dword(header, 24).into(),
            compressed: dword(header, 20).into(),
            offset: dword(header, 42).into(),
        };
        while extra.len() >= 4 {
            let id = word(extra, 0);
            let size = usize::from(word(extra, 2));
            let Some((data, rest)) = extra[4..].split_at_checked(size) else {
                break;
            };
            if id == 1 {
                entry.zip64(data);
                break;
            }
            extra = rest;
        }
        entry
    }

    fn zip64(&mut self, data: &[u8]) {
        // The CLR uses fixed slots for a complete extension and packed
        // slots for a shorter one. Truncated slots retain the sentinel.
        let full = data.len() >= 28;
        let mut next = 0;
        for field in [&mut self.length, &mut self.compressed, &mut self.offset] {
            if *field == u64::from(u32::MAX) {
                if data.len() < next + 8 {
                    return;
                }
                *field = qword(data, next);
                next += 8;
            } else if full {
                next += 8;
            }
        }
        if self.disk == u32::from(u16::MAX) && (full || data.len() >= next + 8) {
            self.disk = dword(data, next);
        }
    }
}

fn index(file: &mut File) -> io::Result<(u32, IndexMap<String, Entry>)> {
    let size = file.metadata()?.len();
    let dir = directory(file, size)?;
    let mut pos = dir.offset;
    let mut entries = IndexMap::new();
    if pos > size {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // The CLR counts complete records, independently of the advertised
    // directory size. Do not preallocate from an untrusted ZIP64 count.
    while size - pos >= 46 {
        let header = at::<46>(file, pos)?;
        if &header[..4] != b"PK\x01\x02" {
            break;
        }
        let name_len = word(&header, 28);
        let extra_len = word(&header, 30);
        let comment_len = word(&header, 32);
        pos += 46 + u64::from(name_len) + u64::from(extra_len) + u64::from(comment_len);
        if pos > size {
            break;
        }
        let mut name = vec![0; usize::from(name_len)];
        file.read_exact(&mut name)?;
        let name = String::from_utf8(name).map_err(|_| io::ErrorKind::InvalidData)?;
        let Some(hash) = name.strip_prefix("sha256/") else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if !lean_closure::address(&format!("sha256:{hash}").encode_utf16().collect::<Vec<_>>()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut extra = vec![0; usize::from(extra_len)];
        file.read_exact(&mut extra)?;
        if entries
            .insert(name, Entry::central(&header, &extra))
            .is_some()
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if entries.len() as u64 != dir.count {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((dir.disk, entries))
}

impl Archive {
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        let path = changed::full_path(path)?;
        let description = |status: &str| {
            format!(
                "Lean statement material archive {status}: {}",
                path.display()
            )
        };
        if !file_exists(&path) {
            return Err(description("is missing"));
        }
        let mut file = SharedFile::open(&path).map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::IsADirectory => {
                format!("Access to the path '{}' is denied.", path.display())
            }
            _ => description("cannot be read"),
        })?;
        let (disk, entries) = index(file.file()).map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => description("is invalid"),
            _ => description("cannot be read"),
        })?;
        Ok(Self {
            file,
            path,
            disk,
            entries,
        })
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub(super) fn length(&self, name: &str) -> Option<u64> {
        self.entries.get(name).map(|entry| entry.length)
    }

    pub(super) fn reader(&mut self, name: &str) -> Result<Box<dyn Read + '_>, String> {
        self.open_reader(name, None).map_err(|e| e.1)
    }

    pub(super) fn open_reader(
        &mut self,
        name: &str,
        demand: Option<usize>,
    ) -> Result<Box<dyn Read + '_>, ReadError> {
        let entry = self.entries.get(name).ok_or_else(|| {
            format!(
                "Lean statement material is missing for {}.",
                name.replacen("sha256/", "sha256:", 1)
            )
        })?;
        match entry.method {
            0 | 8 => {}
            12 => {
                return Err(
                    "The archive entry was compressed using BZip2 and is not supported.".into(),
                );
            }
            14 => {
                return Err(
                    "The archive entry was compressed using LZMA and is not supported.".into(),
                );
            }
            _ => return Err(METHOD.into()),
        }
        if entry.disk != self.disk {
            return Err(SPLIT.into());
        }
        if entry.offset > i64::MAX as u64 {
            return Err(ReadError(
                MaterialFault::InvalidOffset,
                format!("Invalid argument : '{}'", self.path.display()),
            ));
        }
        let file = self.file.file();
        let header = at::<30>(file, entry.offset).map_err(|_| LOCAL)?;
        // The local name and extra field locate the data. The central
        // directory supplies the method and sizes even with a descriptor.
        let start = entry.offset + 30 + u64::from(word(&header, 26)) + u64::from(word(&header, 28));
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if &header[..4] != b"PK\x03\x04"
            || start > size
            || (entry.compressed <= i64::MAX as u64 && entry.compressed > size - start)
        {
            return Err(LOCAL.into());
        }
        file.seek(SeekFrom::Start(start)).map_err(|_| LOCAL)?;
        // SubReadStream casts a negative ZIP64 remainder to a signed
        // 32-bit count. A nonnegative low word still limits the read.
        let length = if entry.compressed > i64::MAX as u64 {
            (entry.compressed as i32).max(0) as u64
        } else {
            entry.compressed
        };
        let compressed = file.take(length);
        let stream: Box<dyn Read + '_> = match entry.method {
            8 => Box::new(deflate::Reader::new(compressed)),
            _ => Box::new(compressed),
        };
        Ok(Box::new(Material {
            stream,
            demand,
            remaining: entry.length,
            entry,
        }))
    }
}

struct Material<'a> {
    stream: Box<dyn Read + 'a>,
    demand: Option<usize>,
    remaining: u64,
    entry: &'a Entry,
}

// Only a count rejected by SubReadStream models an argument exception.
// Never infer it from an unrelated file or decoder error with the same text.
#[derive(Debug)]
pub(super) struct InvalidCount(&'static str);

impl std::fmt::Display for InvalidCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for InvalidCount {}

impl Read for Material<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buf.is_empty() {
            return Ok(0);
        }
        // Header validation happens on open. Only a nonempty read sees
        // the exhausted signed output length, before any input is fetched.
        if lean_report::deflate_exhausted(self.entry.method, self.entry.length) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, SHORT));
        }
        let limit = self.remaining.min(buf.len() as u64) as usize;
        // SubReadStream checks the remaining signed count against the
        // caller's buffer. A whole-body request is independent of Vec growth.
        let stored = self.entry.method == 0;
        let capacity = if stored {
            self.demand.unwrap_or(limit)
        } else {
            deflate::INPUT
        };
        let consumed = if stored {
            self.entry.length - self.remaining
        } else {
            0
        };
        if self.entry.compressed > i64::MAX as u64
            && self.entry.compressed.wrapping_sub(consumed) as i32 as usize > capacity
        {
            let message = match self.entry.method {
                0 => "Specified argument was out of the range of valid values.",
                _ => {
                    "Offset and length were out of bounds for the array or count is greater than the number of elements from index to the end of the source collection. (Parameter 'count')"
                }
            };
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                InvalidCount(message),
            ));
        }
        let n = match self.stream.read(&mut buf[..limit]) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, SHORT)),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, SHORT));
            }
            Ok(n) => n,
            Err(e)
                if self.entry.method == 8
                    && matches!(
                        e.kind(),
                        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData
                    ) =>
            {
                return Err(io::Error::new(io::ErrorKind::InvalidData, METHOD));
            }
            Err(e) => return Err(e),
        };
        self.remaining -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
pub(super) mod tests;
