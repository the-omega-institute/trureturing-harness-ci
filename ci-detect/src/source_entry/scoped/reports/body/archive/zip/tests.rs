use super::*;
use flate2::{Compression, write::DeflateEncoder};
use std::{fs, io::Write, os::unix::fs::symlink};
use tempfile::tempdir;

fn name(ch: char) -> String {
    format!("sha256/{}", ch.to_string().repeat(64))
}

fn put16(b: &mut [u8], offset: usize, n: u16) {
    b[offset..offset + 2].copy_from_slice(&n.to_le_bytes());
}

fn put32(b: &mut [u8], offset: usize, n: u32) {
    b[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
}

fn put64(b: &mut [u8], offset: usize, n: u64) {
    b[offset..offset + 8].copy_from_slice(&n.to_le_bytes());
}

// The local records use data descriptors. Central sizes are authoritative.
pub(in super::super) fn zip(rows: &[(&str, u16, &[u8], u32)]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut directory = Vec::new();
    for &(name, method, body, size) in rows {
        let mut local = [0; 30];
        local[..4].copy_from_slice(b"PK\x03\x04");
        put16(&mut local, 4, 20);
        put16(&mut local, 6, 8);
        put16(&mut local, 8, method);
        put16(&mut local, 26, name.len() as u16);
        let mut central = [0; 46];
        central[..4].copy_from_slice(b"PK\x01\x02");
        put16(&mut central, 6, 20);
        put16(&mut central, 8, 8);
        put16(&mut central, 10, method);
        put32(&mut central, 20, body.len() as u32);
        put32(&mut central, 24, size);
        put16(&mut central, 28, name.len() as u16);
        put32(&mut central, 42, file.len() as u32);
        directory.extend(central);
        directory.extend(name.as_bytes());
        file.extend(local);
        file.extend(name.as_bytes());
        file.extend(body);
        file.extend(b"PK\x07\x08");
        file.extend(&central[16..28]);
    }
    let mut end = [0; 22];
    end[..4].copy_from_slice(b"PK\x05\x06");
    put16(&mut end, 8, rows.len() as u16);
    put16(&mut end, 10, rows.len() as u16);
    put32(&mut end, 12, directory.len() as u32);
    put32(&mut end, 16, file.len() as u32);
    file.extend(directory);
    file.extend(end);
    file
}

fn open(data: &[u8]) -> Archive {
    let temp = tempdir().unwrap();
    let path = temp.path().join("report.materials.zip");
    fs::write(&path, data).unwrap();
    Archive::open(&path).unwrap()
}

fn body(archive: &mut Archive, name: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    archive
        .reader(name)?
        .read_to_end(&mut output)
        .map_err(|e| e.to_string())?;
    Ok(output)
}

#[test]
fn empty_and_truncated_deflate_use_read_exactly_diagnostic() {
    let key = name('a');
    for data in [&[][..], b"\x00", b"\xcbH\xcd\xc9\xc9"] {
        let mut archive = open(&zip(&[(&key, 8, data, 5)]));
        let error = archive
            .reader(&key)
            .unwrap()
            .read_exact(&mut [0; 5])
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(
            error.to_string(),
            "Unable to read beyond the end of the stream."
        );
        assert_eq!(body(&mut archive, &key).unwrap_err(), SHORT);
    }
    let mut archive = open(&zip(&[(&key, 8, &[], 0)]));
    assert!(body(&mut archive, &key).unwrap().is_empty());
}

#[test]
fn bad_distances_and_unfinished_tables_fail_at_the_original_read() {
    let (key, good) = (name('a'), name('b'));
    // Backreferences without history are invalid. An unfinished dynamic
    // table can still be waiting for input when the entry ends.
    for (data, error) in [
        (&b"\x03\x02\x00"[..], METHOD),
        (b"\x82\x8e\xa9\x5a", METHOD),
        (b"\x05\x00\x00\x00\x08\x00\x00\x00", SHORT),
    ] {
        let mut archive = open(&zip(&[
            (&key, 8, data, 5),
            (&good, 8, b"\xcbH\xcd\xc9\xc9\x07\x00", 5),
        ]));
        assert_eq!(body(&mut archive, &key).unwrap_err(), error);
        assert_eq!(body(&mut archive, &good).unwrap(), b"hello");
    }
}

#[test]
fn invalid_next_block_does_not_discard_the_previous_input_chunk() {
    let key = name('a');
    let len = 8192u16 - 5;
    let mut data = vec![0];
    data.extend(len.to_le_bytes());
    data.extend((!len).to_le_bytes());
    data.resize(8192, b'a');
    // Reserved block type after the first full input buffer.
    data.push(7);
    let mut archive = open(&zip(&[(&key, 8, &data, 8192)]));
    let mut stream = archive.reader(&key).unwrap();
    let mut out = [0; 8192];
    assert_eq!(stream.read(&mut out).unwrap(), len as usize);
    assert!(out[..len as usize].iter().all(|&b| b == b'a'));
    assert_eq!(stream.read(&mut out).unwrap_err().to_string(), METHOD);
}

#[test]
fn invalid_stream_is_distinct_from_short_read_and_does_not_poison_the_file() {
    let (a, b) = (name('a'), name('b'));
    let mut archive = open(&zip(&[(&a, 8, b"\xff", 1), (&b, 0, b"ok", 2)]));
    assert_eq!(body(&mut archive, &a).unwrap_err(), METHOD);
    assert_eq!(body(&mut archive, &b).unwrap(), b"ok");
    assert_eq!(body(&mut archive, &a).unwrap_err(), METHOD);
}

#[test]
fn stored_and_deflated_members_are_bounded_and_reopenable_after_replacement() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.zip");
    let a = name('a');
    let b = name('b');
    let plain = b"several chunks of statement text".repeat(8000);
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&plain).unwrap();
    let deflated = encoder.finish().unwrap();
    let mut data = zip(&[
        (&b, 0, b"old trailing", 3),
        (&a, 8, &deflated, plain.len() as u32),
    ]);
    data[30] = 0xff; // The local name is skipped, and the CRC is not checked.
    fs::write(&path, data).unwrap();
    let mut old = Archive::open(&path).unwrap();
    let next = dir.path().join("next");
    fs::write(&next, zip(&[(&b, 0, b"new", 3)])).unwrap();
    fs::rename(next, &path).unwrap();
    assert_eq!(old.names().collect::<Vec<_>>(), [b.as_str(), a.as_str()]);
    assert_eq!(old.length(&a), Some(plain.len() as u64));
    assert_eq!(old.length(&name('c')), None);
    old.reader(&a).unwrap().read_exact(&mut [0; 7]).unwrap();
    assert_eq!(body(&mut old, &b).unwrap(), b"old");
    assert_eq!(body(&mut old, &a).unwrap(), plain);
    assert_eq!(
        body(&mut Archive::open(&path).unwrap(), &b).unwrap(),
        b"new"
    );
}

#[test]
fn load_distinguishes_missing_unreadable_and_invalid() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("absent");
    for path in [&path, dir.path()] {
        assert_eq!(
            Archive::open(path).unwrap_err(),
            format!(
                "Lean statement material archive is missing: {}",
                path.display()
            )
        );
    }
    let link = dir.path().join("link");
    symlink(&path, &link).unwrap();
    assert_eq!(
        Archive::open(&link).unwrap_err(),
        format!(
            "Lean statement material archive cannot be read: {}",
            link.display()
        )
    );
    let key = name('a');
    let invalid = format!(
        "Lean statement material archive is invalid: {}",
        path.display()
    );
    let mut truncated = zip(&[(&key, 0, b"", 0)]);
    truncated.pop();
    let mut non_utf8 = zip(&[(&key, 0, b"", 0)]);
    let offset = dword(&non_utf8, non_utf8.len() - 6) as usize;
    non_utf8[offset + 46] = 0xff;
    for data in [
        vec![],
        truncated,
        non_utf8,
        zip(&[(&key, 0, b"", 0), (&key, 0, b"", 0)]),
    ] {
        fs::write(&path, data).unwrap();
        assert_eq!(Archive::open(&path).unwrap_err(), invalid);
    }
    for name in [
        name('A'),
        format!("{key}\r\n"),
        format!("{key}\0"),
        key.replace('/', ":"),
        "../x".into(),
    ] {
        fs::write(&path, zip(&[(&name, 0, b"", 0)])).unwrap();
        assert_eq!(Archive::open(&path).unwrap_err(), invalid);
    }
    assert_eq!(open(&zip(&[])).names().count(), 0);
}

#[test]
fn original_regex_accepts_one_terminal_lf_and_preserves_ordinal_names() {
    let a = name('a');
    let b = format!("{a}\n");
    let mut data = zip(&[(&a, 0, b"a", 1), (&b, 0, b"b", 1)]);
    let pos = data.len() - 2;
    put16(&mut data, pos, u16::MAX);
    data.extend(vec![0; u16::MAX as usize]);
    let mut archive = open(&data);
    assert_eq!(body(&mut archive, &a).unwrap(), b"a");
    assert_eq!(body(&mut archive, &b).unwrap(), b"b");
}

#[test]
fn local_errors_are_lazy_even_for_empty_entries_and_follow_method_then_disk() {
    let key = name('a');
    for (method, disk, error) in [
        (
            12,
            1,
            "The archive entry was compressed using BZip2 and is not supported.",
        ),
        (
            14,
            1,
            "The archive entry was compressed using LZMA and is not supported.",
        ),
        (99, 1, METHOD),
        (0, 1, SPLIT),
        (0, 0, LOCAL),
        (8, 0, LOCAL),
    ] {
        let mut data = zip(&[(&key, method, b"", 0)]);
        data[0] = 0;
        let start = dword(&data, data.len() - 6) as usize;
        put16(&mut data, start + 34, disk);
        let mut archive = open(&data);
        assert_eq!(archive.length(&key), Some(0));
        assert_eq!(archive.reader(&key).err().as_deref(), Some(error));
    }
}

fn zip64(key: &str, length: u64) -> Vec<u8> {
    zip64_entry(key, 0, b"hello", length)
}

pub(in super::super) fn zip64_entry(key: &str, method: u16, body: &[u8], length: u64) -> Vec<u8> {
    let mut data = zip(&[(key, method, body, u32::MAX)]);
    let start = dword(&data, data.len() - 6) as usize;
    data.truncate(data.len() - 22);
    put32(&mut data, start + 20, u32::MAX);
    put32(&mut data, start + 42, u32::MAX);
    put16(&mut data, start + 30, 28);
    let mut extra = [0u8; 28];
    put16(&mut extra, 0, 1);
    put16(&mut extra, 2, 24);
    put64(&mut extra, 4, length);
    put64(&mut extra, 12, body.len() as u64);
    put64(&mut extra, 20, 0);
    data.extend(extra);
    let mut record = [0u8; 56];
    record[..4].copy_from_slice(b"PK\x06\x06");
    put64(&mut record, 4, 44);
    put16(&mut record, 12, 45);
    put16(&mut record, 14, 45);
    put64(&mut record, 24, 1);
    put64(&mut record, 32, 1);
    put64(&mut record, 40, (data.len() - start) as u64);
    put64(&mut record, 48, start as u64);
    let mut locator = [0u8; 20];
    locator[..4].copy_from_slice(b"PK\x06\x07");
    put64(&mut locator, 8, data.len() as u64);
    put32(&mut locator, 16, 1);
    data.extend(record);
    data.extend(locator);
    data.extend(b"PK\x05\x06");
    data.extend([0xff; 16]);
    data.extend([0; 2]);
    data
}

#[test]
fn stored_negative_zip64_count_tracks_the_remaining_low_word() {
    let key = name('a');
    for n in [3, 4] {
        let mut data = zip64(&key, 5);
        let start = data.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
        put64(&mut data, start + 46 + key.len() + 12, (1u64 << 63) + n);
        let mut archive = open(&data);
        let mut stream = archive.reader(&key).unwrap();
        let mut block = [0; 5];
        assert_eq!(stream.read(&mut block).unwrap(), n as usize);
        assert_eq!(
            stream
                .read(&mut block[n as usize..])
                .unwrap_err()
                .to_string(),
            SHORT
        );
    }
}

#[test]
fn zip64_exposes_all_length_bits_and_does_not_allocate_the_declared_size() {
    let a = name('a');
    let mut archive = open(&zip64(&a, 5));
    assert_eq!(body(&mut archive, &a).unwrap(), b"hello");
    for length in [u64::from(u32::MAX) + 1, u64::MAX, i64::MIN as u64] {
        let mut archive = open(&zip64(&a, length));
        assert_eq!(archive.length(&a), Some(length));
        assert_eq!(body(&mut archive, &a).unwrap_err(), SHORT);
    }
}
