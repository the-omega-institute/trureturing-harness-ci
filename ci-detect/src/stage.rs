use crate::policy::stage;
use std::{mem, ptr, slice};

fn valid_span<T>(data: *const T, len: usize) -> bool {
    !data.is_null()
        && data.is_aligned()
        && len <= isize::MAX as usize / mem::size_of::<T>()
        && data.addr().checked_add(len * mem::size_of::<T>()).is_some()
}

/// # Safety
/// facts contains count readable bytes and selected contains capacity writable
/// i32 values for the duration of this call. Pointers are borrowed only for
/// the call and are never retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_stage_decision_v1(
    facts: *const u8,
    count: i32,
    selected: *mut i32,
    capacity: i32,
) -> i32 {
    if count < 0 || capacity < 0 {
        return -1;
    }
    if count == 0 {
        return 0;
    }
    let count = count as usize;
    if !valid_span(facts, count) {
        return -1;
    }
    let bytes = unsafe { slice::from_raw_parts(facts, count) };
    let Some((code, indices)) = stage::decide(bytes) else {
        return -1;
    };
    let capacity = capacity as usize;
    if indices.len() > capacity {
        return -1;
    }
    let write_len = indices.len() + usize::from(indices.len() < capacity);
    if write_len != 0 && !valid_span(selected, write_len) {
        return -1;
    }
    if !indices.is_empty() {
        unsafe { ptr::copy_nonoverlapping(indices.as_ptr(), selected, indices.len()) };
    }
    if indices.len() < capacity {
        unsafe { selected.add(indices.len()).write(-1) };
    }
    code
}

/// # Safety
/// input contains len readable UTF-16 units. A nonzero capacity requires an
/// aligned writable out pointer. The query form uses capacity zero and performs
/// no output write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_stage_line_v1(
    input: *const u16,
    len: i32,
    out: *mut u16,
    capacity: i32,
) -> i32 {
    if len < 0 || capacity < 0 {
        return -1;
    }
    let len = len as usize;
    if !valid_span(input, len) {
        return -1;
    }
    let capacity = capacity as usize;
    if capacity > 0 && (out.is_null() || !out.is_aligned()) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let units = unsafe { slice::from_raw_parts(input, len) };
        let formatted = stage::line(units);
        let Ok(required) = i32::try_from(formatted.len()) else {
            return -1;
        };
        if capacity < formatted.len() {
            return required;
        }
        if !formatted.is_empty() && !valid_span(out, formatted.len()) {
            return -1;
        }
        unsafe { ptr::copy_nonoverlapping(formatted.as_ptr(), out, formatted.len()) };
        required
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call_decision(facts: &[u8], output: &mut [i32]) -> i32 {
        unsafe {
            trureturing_stage_decision_v1(
                facts.as_ptr(),
                facts.len() as i32,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    }

    #[test]
    fn decision_preserves_blocking_indices_and_timing_bit() {
        let facts = [0, 1, 2, 3];
        let mut output = [0; 5];
        assert_eq!(call_decision(&facts, &mut output), 5);
        assert_eq!(&output[..3], &[1, 2, -1]);
        assert_eq!(output[3], 0);
    }

    #[test]
    fn full_blocking_capacity_has_no_sentinel_and_empty_does_not_write() {
        let facts = [1, 1];
        let mut output = [0; 2];
        assert_eq!(call_decision(&facts, &mut output), 5);
        assert_eq!(output, [0, 1]);
        assert_eq!(
            unsafe {
                trureturing_stage_decision_v1(std::ptr::dangling(), 0, std::ptr::null_mut(), 0)
            },
            0
        );
    }

    #[test]
    fn human_gate_only_is_annotation_without_timing_block() {
        let facts = [3, 0, 2];
        let mut output = [0; 3];
        assert_eq!(call_decision(&facts, &mut output), 1);
        assert_eq!(output, [2, -1, 0]);
    }

    #[test]
    fn malformed_decision_input_is_rejected() {
        let mut output = [0; 1];
        assert_eq!(
            unsafe { trureturing_stage_decision_v1(std::ptr::null(), 1, output.as_mut_ptr(), 1) },
            -1
        );
        assert_eq!(call_decision(&[4], &mut output), -1);
        assert_eq!(
            unsafe { trureturing_stage_decision_v1([1].as_ptr(), 1, output.as_mut_ptr(), 0) },
            -1
        );
    }

    fn call_line(input: &[u16], output: &mut [u16]) -> i32 {
        unsafe {
            trureturing_stage_line_v1(
                input.as_ptr(),
                input.len() as i32,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    }

    #[test]
    fn line_query_and_write_match_replace_line_endings_contract() {
        let input: Vec<u16> = "a\r\nb\n##[c\u{2028}\u{000b}".encode_utf16().collect();
        let expected: Vec<u16> = "a b ##\\u005Bc \u{000b}\n".encode_utf16().collect();
        let query = unsafe {
            trureturing_stage_line_v1(input.as_ptr(), input.len() as i32, std::ptr::null_mut(), 0)
        };
        assert_eq!(query, expected.len() as i32);
        let mut output = vec![0; expected.len()];
        assert_eq!(call_line(&input, &mut output), query);
        assert_eq!(output, expected);
    }

    #[test]
    fn line_preserves_utf16_units_and_reports_short_capacity() {
        let input = [0xd800_u16];
        let query =
            unsafe { trureturing_stage_line_v1(input.as_ptr(), 1, std::ptr::null_mut(), 0) };
        assert_eq!(query, 2);
        let mut short = [0_u16; 1];
        assert_eq!(call_line(&input, &mut short), 2);
        assert_eq!(short, [0]);
    }

    #[test]
    fn malformed_line_pointers_are_rejected() {
        let mut output = [0_u16; 1];
        assert_eq!(
            unsafe { trureturing_stage_line_v1(std::ptr::null(), 0, output.as_mut_ptr(), 1) },
            -1
        );
        assert_eq!(
            unsafe { trureturing_stage_line_v1([1].as_ptr(), -1, output.as_mut_ptr(), 1) },
            -1
        );
    }
}
