use super::*;
use flate2::{Compression, write::GzEncoder};
use std::io::Write;

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut zip = GzEncoder::new(Vec::new(), Compression::default());
    zip.write_all(data).unwrap();
    zip.finish().unwrap()
}

// Write the name literally, including spellings a tar builder would normalize or reject.
fn header(name: &[u8], kind: u8, mode: u32, size: u64) -> Header {
    let mut h = Header::new_ustar();
    h.as_old_mut().name[..name.len()].copy_from_slice(name);
    h.as_old_mut().linkflag[0] = kind;
    h.set_mode(mode);
    h.set_size(size);
    h.set_cksum();
    h
}

fn append(raw: &mut Vec<u8>, name: &[u8], kind: u8, mode: u32, body: &[u8]) {
    let h = header(name, kind, mode, body.len() as u64);
    raw.extend_from_slice(h.as_bytes());
    raw.extend_from_slice(body);
    raw.resize(raw.len().next_multiple_of(BLOCK), 0);
}

fn read(raw: &[u8]) -> Result<IndexMap<String, Member>> {
    let mut data = raw.to_vec();
    data.extend_from_slice(&[0; BLOCK]);
    parse(gzip(&data).as_slice())
}

#[test]
fn raw_bytes_v7_mode_and_ordinal_insertion_order() {
    let mut data = vec![];
    append(&mut data, b"../ignored/", b'5', 0o755, b"");
    append(&mut data, b"tools/z", 0, 0o011, b"\xff\0\xfe");
    append(&mut data, b"tools/Z", b'0', 0o100, b"");
    append(&mut data, b"tools/\xff.txt", b'0', 0, b"text");
    append(&mut data, "tools/火箭🚀 ".as_bytes(), b'0', 0o655, b" ");
    let files = read(&data).unwrap();
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        ["tools/z", "tools/Z", "tools/�.txt", "tools/火箭🚀 "]
    );
    assert_eq!(files["tools/z"].mode, "100644");
    assert_eq!(&*files["tools/z"].body, b"\xff\0\xfe");
    let expected: [u8; 32] = Sha256::digest(b"\xff\0\xfe").into();
    assert_eq!(files["tools/z"].hash, expected);
    assert_eq!(files["tools/Z"].mode, "100755");
    assert!(files["tools/Z"].body.is_empty());
    assert_eq!(files["tools/火箭🚀 "].mode, "100644");
}

#[test]
fn only_regular_tool_paths_are_allowed_and_directories_do_not_count() {
    let mut data = vec![];
    append(&mut data, b"outside/", b'5', 0o755, b"");
    assert_eq!(read(&data).unwrap_err(), "empty tools release");
    for kind in *b"123467" {
        let bad = header(b"tools/link", kind, 0o777, 0);
        assert_eq!(
            read(bad.as_bytes()).unwrap_err(),
            "invalid tools release member: tools/link"
        );
    }
    for name in [
        "tools",
        "Tools/a",
        "tool/a",
        "./tools/a",
        "tools/a/",
        "tools//a",
        "tools/./a",
        "tools/../a",
        "/tools/a",
        "tools/a\\b",
    ] {
        let bad = header(name.as_bytes(), b'0', 0, 0);
        assert_eq!(
            read(bad.as_bytes()).unwrap_err(),
            format!("invalid tools release member: {name}")
        );
    }
}

#[test]
fn duplicate_follows_body_but_precedes_padding_and_later_errors() {
    let mut data = vec![];
    append(&mut data, b"tools/a", b'0', 0o644, b"x");
    data.extend_from_slice(header(b"tools/a", b'0', 0o755, 2).as_bytes());
    data.push(b'y');
    assert_eq!(parse(gzip(&data).as_slice()).unwrap_err(), SHORT);
    data.push(b'z');
    let duplicate = "An item with the same key has already been added. Key: tools/a";
    assert_eq!(parse(gzip(&data).as_slice()).unwrap_err(), duplicate);
    data.resize(4 * BLOCK, 0);
    append(&mut data, b"invalid", b'0', 0, b"");
    assert_eq!(read(&data).unwrap_err(), duplicate);
    assert_eq!(
        read(&data[4 * BLOCK..]).unwrap_err(),
        "invalid tools release member: invalid"
    );
    assert!(read(&data[..2 * BLOCK]).is_ok());
}

#[test]
fn number_errors_and_zero_checksum_stop_before_member_policy() {
    let mut h = header(b"tools/a", b'0', 0o644, 0);
    h.as_old_mut().cksum.copy_from_slice(b"000001\0 ");
    assert!(read(h.as_bytes()).unwrap().contains_key("tools/a"));
    h.as_old_mut().name[0] = b'T';
    assert_eq!(
        read(h.as_bytes()).unwrap_err(),
        "invalid tools release member: Tools/a"
    );
    h.as_old_mut().cksum.copy_from_slice(b"000000\0 ");
    assert_eq!(read(h.as_bytes()).unwrap_err(), "empty tools release");
    for offset in [100, 108, 116, 124, 136, 148] {
        let mut invalid = header(b"other", b'0', 0, 0);
        invalid.as_mut_bytes()[offset] = b'x';
        assert_eq!(read(invalid.as_bytes()).unwrap_err(), NUMBER);
    }
    assert_eq!(read(&[b'Z'; BLOCK]).unwrap_err(), NUMBER);
}

#[test]
fn checked_size_after_member_validation_and_before_reading() {
    let limit = i32::MAX as u64;
    for (name, size, expected) in [
        ("other", limit + 1, "invalid tools release member: other"),
        (
            "tools/huge",
            limit + 1,
            "Arithmetic operation resulted in an overflow.",
        ),
        ("tools/huge", limit, SHORT),
    ] {
        let h = header(name.as_bytes(), b'0', 0o644, size);
        assert_eq!(parse(gzip(h.as_bytes()).as_slice()).unwrap_err(), expected);
    }
}

#[test]
fn exact_read_requires_body_padding_and_the_next_header() {
    let mut data = vec![];
    append(&mut data, b"tools/a", b'0', 0o644, b"abcde");
    data.extend_from_slice(&[0; BLOCK]);
    assert_eq!(
        parse(&[][..]).unwrap_err(),
        "Unable to read beyond the end of the stream."
    );
    assert_eq!(
        parse(&b"Not gzip\n"[..]).unwrap_err(),
        "The archive entry was compressed using an unsupported compression method."
    );
    for length in [0, 17, 511, 514, 517, 1023, 1024, 1535] {
        assert_eq!(
            parse(gzip(&data[..length]).as_slice()).unwrap_err(),
            SHORT,
            "{length}"
        );
    }
    assert!(parse(gzip(&data).as_slice()).is_ok());
}

#[test]
fn first_end_block_stops_before_later_headers_or_gzip_trailer() {
    let mut data = vec![];
    append(&mut data, b"tools/a", b'0', 0o644, b"abc");
    data.extend_from_slice(&[0; BLOCK]);
    append(&mut data, b"bad", b'0', 0o644, b"");
    let mut compressed = gzip(&data);
    let trailer = compressed.len() - 8;
    compressed[trailer] ^= 1;
    assert_eq!(parse(compressed.as_slice()).unwrap().len(), 1);
    compressed.truncate(trailer);
    assert_eq!(parse(compressed.as_slice()).unwrap().len(), 1);
    assert_eq!(read(&data[2 * BLOCK..]).unwrap_err(), "empty tools release");
}

#[test]
fn pax_and_gnu_names_apply_to_one_member_and_go_through_the_same_policy() {
    for name in [
        format!("tools/{}", "a".repeat(144)),
        format!("tools/{}/../x", "a".repeat(144)),
    ] {
        for kind in *b"xL" {
            let metadata = if kind == b'x' {
                format!("{} path={name}\n", name.len() + 10)
            } else {
                format!("{name}\0")
            };
            let mut data = vec![];
            append(&mut data, b"extension", kind, 0, metadata.as_bytes());
            append(&mut data, b"tools/short", b'0', 0o744, b"abc");
            append(&mut data, b"tools/next", b'0', 0o644, b"def");
            if name.ends_with("/../x") {
                assert_eq!(
                    read(&data).unwrap_err(),
                    format!("invalid tools release member: {name}")
                );
            } else {
                let files = read(&data).unwrap();
                assert_eq!(&*files[&name].body, b"abc");
                assert_eq!(&*files["tools/next"].body, b"def");
            }
        }
    }
}
