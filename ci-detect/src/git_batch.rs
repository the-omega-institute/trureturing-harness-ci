//! Shared Git cat-file --batch frame validation for protected snapshots.
use crate::policy;

const INVALID: i64 = -1;
const UTF8: i64 = -2;
const TOO_LARGE: i64 = -3;

pub(crate) fn frame(
    data: &[u8],
    oid: &[u16],
    expected: i64,
    streamed: bool,
    retained: bool,
) -> Result<(i64, usize), i64> {
    let end = data.iter().position(|&b| b == b'\n').ok_or(INVALID)?;
    if streamed && end > 256 {
        return Err(INVALID);
    }
    let line = std::str::from_utf8(&data[..end]).map_err(|_| UTF8)?;
    let mut fields = line.split(' ').filter(|part| !part.is_empty());
    let (Some(id), Some(kind), Some(count)) = (fields.next(), fields.next(), fields.next()) else {
        return Err(INVALID);
    };
    // NumberStyles.None tolerates trailing NUL padding but rejects signs.
    let digits = count.trim_end_matches('\0');
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(INVALID);
    }
    let size = digits.parse::<i64>().map_err(|_| INVALID)?;
    if !policy::git_batch_header(
        id.encode_utf16().eq(oid.iter().copied()),
        kind == "blob",
        fields.next().is_none(),
        size,
        expected,
        streamed,
        end,
    ) {
        return Err(INVALID);
    }
    let body = end + 1;
    if streamed {
        if retained && size > i32::MAX as i64 {
            return Err(TOO_LARGE);
        }
    } else {
        let stop = policy::git_batch_end(
            body,
            usize::try_from(size).map_err(|_| INVALID)?,
            data.len(),
        )
        .ok_or(INVALID)?;
        if !policy::git_batch_boundary(false, true, data[stop] as i32) {
            return Err(INVALID);
        }
    }
    Ok((size, body))
}

/// # Safety
/// The caller owns len bytes, oid_len UTF-16 units and a disjoint writable body offset.
/// Mode 0 supplies a full batch, 1 a retained stream header and 2 a digest-only header.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_git_batch_v1(
    data: *const u8,
    len: i32,
    start: i32,
    oid: *const u16,
    oid_len: i32,
    expected: i64,
    mode: i32,
    body: *mut i32,
) -> i64 {
    if data.is_null()
        || start < 0
        || start > len
        || oid.is_null()
        || !oid.is_aligned()
        || oid_len <= 0
        || body.is_null()
        || !body.is_aligned()
        || !(0..=2).contains(&mode)
    {
        return INVALID;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    let id = unsafe { std::slice::from_raw_parts(oid, oid_len as usize) };
    match std::panic::catch_unwind(|| {
        frame(&bytes[start as usize..], id, expected, mode != 0, mode == 1)
    }) {
        Ok(Ok((size, offset))) => {
            unsafe {
                body.write(start + offset as i32);
            }
            size
        }
        Ok(Err(code)) => code,
        Err(_) => INVALID,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_git_batch_limit_v1(used: i32, size: i64, oid_len: i32) -> i32 {
    policy::git_batch_limit(used, size, oid_len)
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_git_batch_boundary_v1(
    terminal: i32,
    complete: i32,
    next: i32,
) -> i32 {
    policy::git_batch_boundary(terminal != 0, complete != 0, next) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &[u16] = &[105, 100];
    #[test]
    fn complete_binary_frames_need_all_bytes_and_the_exact_separator() {
        let raw = b"id  blob  3\nx\0\n\n";
        for n in 0..raw.len() {
            assert_eq!(frame(&raw[..n], ID, 3, false, true), Err(INVALID));
        }
        assert_eq!(frame(raw, ID, 3, false, true), Ok((3, 12)));
        assert_eq!(frame(b"id blob 0\n\n", ID, 0, false, true), Ok((0, 10)));
        assert_eq!(frame(b"id blob 0\n!", ID, 0, false, true), Err(INVALID));
        assert!(!policy::git_batch_boundary(false, false, 10));
        assert!(!policy::git_batch_boundary(false, true, -1));
        assert!(policy::git_batch_boundary(true, true, -1));
        assert!(!policy::git_batch_boundary(true, true, 10));
    }
    #[test]
    fn invalid_header_and_encoding_classification() {
        for text in [
            "id tree 3",
            "ii blob 3",
            "id blob +3",
            "id blob -3",
            "id blob 3 extra",
            "id blob 4",
            "id blob 9223372036854775808",
            "id blob",
            "id blob 3\r",
        ] {
            assert_eq!(
                frame(format!("{text}\nxyz\n").as_bytes(), ID, 3, false, true),
                Err(INVALID)
            );
        }
        assert_eq!(frame(b"id blob \xff\n", ID, 3, true, true), Err(UTF8));
        assert_eq!(frame(b"id blob 03\0\n", ID, 3, true, true), Ok((3, 12)));
    }
    #[test]
    fn projections_keep_the_header_budget_and_large_digest_only_objects() {
        for n in [256, 257] {
            let header = format!("id{}blob 3\n", " ".repeat(n - 8));
            assert_eq!(
                frame(header.as_bytes(), ID, 3, true, false).is_ok(),
                n == 256
            );
        }
        let header = b"id blob 2147483648\n";
        assert_eq!(frame(header, ID, 2147483648, true, true), Err(TOO_LARGE));
        assert_eq!(
            frame(header, ID, 2147483648, true, false),
            Ok((2147483648, header.len()))
        );
    }
    #[test]
    fn limit_and_frame_offsets_do_not_wrap() {
        let limit = i32::MAX as i64 - 64 - 40;
        assert_eq!(policy::git_batch_limit(0, limit, 40), i32::MAX);
        assert_eq!(policy::git_batch_limit(1, limit, 40), -1);
        assert_eq!(policy::git_batch_limit(0, i64::MAX, 40), -1);
        assert_eq!(policy::git_batch_end(3, usize::MAX, 10), None);
        let data = b"old\nid blob 1\nX\n";
        let mut start = 0;
        let size = unsafe {
            trureturing_git_batch_v1(
                data.as_ptr(),
                data.len() as i32,
                4,
                ID.as_ptr(),
                2,
                1,
                0,
                &mut start,
            )
        };
        assert_eq!((size, start), (1, 14));
    }
}
