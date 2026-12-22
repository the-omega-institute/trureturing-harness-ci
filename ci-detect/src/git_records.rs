//! Decode one Git inventory row in a caller-owned streaming buffer.
use crate::policy;

#[repr(C)]
#[derive(Default)]
pub struct Record {
    pub(crate) mode: [i32; 2],
    pub(crate) kind: [i32; 2],
    pub(crate) oid: [i32; 2],
    pub(crate) path: [i32; 2],
    pub(crate) size: i64,
}

pub(crate) fn decode(tree: bool, data: &[u8], scanned: usize, row: &mut Record) -> i32 {
    let Some(offset) = policy::git_record_end(&data[scanned..]) else {
        return 0;
    };
    let end = scanned + offset;
    let record = &data[..end];
    let Some(tab) = record.iter().position(|b| *b == b'\t').filter(|i| *i > 0) else {
        return -1;
    };
    let Ok(text) = std::str::from_utf8(record) else {
        return -2;
    };
    let path = &text[tab + 1..];
    let span = |part: &str| {
        [
            (part.as_ptr() as usize - data.as_ptr() as usize) as i32,
            part.len() as i32,
        ]
    };
    row.path = span(path);
    let mut fields = text[..tab]
        .split(' ')
        .filter(|s| !tree || !s.is_empty())
        .take(5);
    let (Some(mode), Some(second), Some(third)) = (fields.next(), fields.next(), fields.next())
    else {
        return -3;
    };
    let size = fields.next();
    let count = if fields.next().is_some() {
        5
    } else if size.is_some() {
        4
    } else {
        3
    };
    if !policy::git_fields(
        tree,
        count,
        third == "0",
        !tree || policy::repository_path(&path.encode_utf16().collect::<Vec<_>>()),
    ) {
        return -3;
    }
    row.mode = span(mode);
    row.oid = span(if tree { third } else { second });
    row.kind = if tree { span(second) } else { [0, 0] };
    row.size = match size {
        None | Some("-") => -1,
        Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => match s.parse::<i64>() {
            Ok(n) => n,
            Err(_) => return -3,
        },
        _ => return -3,
    };
    (end + 1) as i32
}

/// # Safety
/// The caller provides len readable bytes, the length already scanned for NUL
/// in the current row, and a disjoint writable record for byte offsets.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_git_record_v1(
    tree: i32,
    data: *const u8,
    len: i32,
    start: i32,
    scanned: i32,
    row: *mut Record,
) -> i32 {
    if data.is_null()
        || row.is_null()
        || !row.is_aligned()
        || !(0..=1).contains(&tree)
        || start < 0
        || start > len
        || scanned < 0
        || scanned > len - start
    {
        return -4;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    unsafe { row.write(Record::default()) };
    let row = unsafe { &mut *row };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode(tree == 1, &bytes[start as usize..], scanned as usize, row)
    }))
    .unwrap_or(-4)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abi_offsets_are_relative_to_each_row() {
        let data = b"previous\0mode blob hash 42\tfile\0tail";
        let mut row = Record::default();
        let mut parse = |start, scanned| unsafe {
            trureturing_git_record_v1(
                1,
                data.as_ptr(),
                data.len() as i32,
                start,
                scanned,
                &mut row,
            )
        };
        assert_eq!(parse(-1, 0), -4);
        assert_eq!(parse(9, -1), -4);
        assert_eq!(parse(9, data.len() as i32), -4);
        assert_eq!(parse(9, 8), 23);
        assert_eq!(row.mode, [0, 4]);
        assert_eq!(row.kind, [5, 4]);
        assert_eq!(row.oid, [10, 4]);
        assert_eq!(row.path, [18, 4]);
        assert_eq!(row.size, 42);
    }

    #[test]
    fn incremental_boundary_and_ordinal_stages() {
        let mut row = Record::default();
        let text = b"100755 oid 0\tdir/one\ttwo\0next";
        let end = text.len() - 4;
        for n in 0..end {
            assert_eq!(decode(false, &text[..n], 0, &mut row), 0);
            assert_eq!(decode(false, text, n, &mut row), end as i32);
            assert_eq!(row.path, [13, 11]);
            assert_eq!(row.oid, [7, 3]);
        }
        assert_eq!(decode(false, b"100644 oid 2\tname\0", 0, &mut row), -3);
        assert_eq!(decode(false, b"100644 oid 0\t\xff\0", 0, &mut row), -2);
    }
    #[test]
    fn tree_is_strict_about_path_and_unsigned_size() {
        let mut row = Record::default();
        for input in [
            "100644 blob oid 1\t../out\0",
            "100644 blob oid +1\tpath\0",
            "100644 blob oid 9223372036854775808\tpath\0",
            "100644 blob oid -1\tpath\0",
        ] {
            assert_eq!(decode(true, input.as_bytes(), 0, &mut row), -3);
        }
        for (field, size) in [("  10", 10), (" -", -1), ("", -1)] {
            let text = format!("100644 blob oid{field}\tfile\0");
            assert_eq!(
                decode(true, text.as_bytes(), 0, &mut row),
                text.len() as i32
            );
            assert_eq!(row.size, size);
        }
    }
}
