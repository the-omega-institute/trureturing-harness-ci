use crate::policy::source_catalog;
use std::{mem, ptr, slice};

fn valid_span<T>(data: *const T, len: usize) -> bool {
    !data.is_null()
        && data.is_aligned()
        && len <= isize::MAX as usize / mem::size_of::<T>()
        && data.addr().checked_add(len * mem::size_of::<T>()).is_some()
}

/// # Safety
/// The caller supplies a writable output buffer of at least capacity bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_source_command_v1(
    count: i32,
    current: u32,
    protected: u32,
    output: *mut u8,
    capacity: i32,
) -> i32 {
    if count < 0 || current > 1 || protected > 1 || capacity < 0 {
        return -1;
    }
    let steps = source_catalog::command(count as usize, current == 1, protected == 1);
    if steps.len() > capacity as usize || !valid_span(output, steps.len()) {
        return -1;
    }
    unsafe { ptr::copy_nonoverlapping(steps.as_ptr(), output, steps.len()) };
    steps.len() as i32
}

/// # Safety
/// The input tables contain the stated readable entries and `output` contains
/// `capacity` writable i32 entries for the duration of this call. No pointer
/// escapes the call and the output table is disjoint from both inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_source_catalog_v1(
    stages: *const i32,
    len: i32,
    priority: *const u8,
    count: i32,
    output: *mut i32,
    capacity: i32,
) -> i32 {
    if len < 0 || count < 0 || capacity < 0 {
        return -1;
    }
    let len = len as usize;
    let count = count as usize;
    let capacity = capacity as usize;
    if !valid_span(stages, len) || !valid_span(priority, count) {
        return -1;
    }
    let stage_values = unsafe { slice::from_raw_parts(stages, len) };
    let priority_values = unsafe { slice::from_raw_parts(priority, count) };
    let Some(rows) = source_catalog::plan(stage_values, priority_values) else {
        return -1;
    };
    if rows.len() > capacity || !valid_span(output, rows.len()) {
        return -1;
    }
    unsafe { ptr::copy_nonoverlapping(rows.as_ptr(), output, rows.len()) };
    i32::try_from(rows.len()).unwrap_or(-1)
}

/// # Safety
/// `output` points to two writable i32 entries for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_stamp_v1(
    descriptor_severity: i32,
    descriptor_effect: i32,
    override_effect: i32,
    output: *mut i32,
) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return -1;
    }
    let Some((severity, effect)) =
        source_catalog::stamp(descriptor_severity, descriptor_effect, override_effect)
    else {
        return -1;
    };
    unsafe {
        output.write(severity);
        output.add(1).write(effect);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_command_checks_shape_before_reading_and_checks_the_plane_before_decoding() {
        let mut output = [0; 7];
        for count in 0..=5 {
            for current in [0, 1] {
                for protected in [0, 1] {
                    let n = unsafe {
                        trureturing_source_command_v1(
                            count,
                            current,
                            protected,
                            output.as_mut_ptr(),
                            7,
                        )
                    };
                    let expected: &[u8] = match (count, current, protected) {
                        (1, 1, _) => &[1, 5, 6, 7],
                        (3, 1, 1) => &[1, 2, 3, 4, 5, 6, 7],
                        _ => &[],
                    };
                    assert_eq!(n as usize, expected.len());
                    assert_eq!(&output[..n as usize], expected);
                }
            }
        }
        for (count, flag, capacity) in [(-1, 1, 7), (1, 2, 7), (3, 1, 6), (1, 1, -1)] {
            output.fill(42);
            let result = unsafe {
                trureturing_source_command_v1(count, flag, 1, output.as_mut_ptr(), capacity)
            };
            assert_eq!(result, -1);
            assert_eq!(output, [42; 7]);
        }
    }

    fn plan(stages: &[i32], priority: &[u8], output: &mut [i32]) -> i32 {
        unsafe {
            trureturing_source_catalog_v1(
                stages.as_ptr(),
                stages.len() as i32,
                priority.as_ptr(),
                priority.len() as i32,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    }

    #[test]
    fn source_plan_prefixes_current_and_preserves_remaining_priority() {
        let priority = [22, 3, 15, 2, 15, 30];
        let mut output = [0; 16];
        assert_eq!(plan(&[2], &priority, &mut output), 7);
        assert_eq!(&output[..7], &[0, 2, 3, 15, 22, 2, 30]);
        assert_eq!(plan(&[1, 2], &priority, &mut output), 8);
        assert_eq!(&output[..8], &[0, 1, 2, 3, 15, 22, 2, 30]);
    }

    #[test]
    fn malformed_stages_and_capacity_fail_without_writing() {
        let priority = [22_u8];
        let mut output = [77_i32; 8];
        assert_eq!(plan(&[], &priority, &mut output), -1);
        assert_eq!(plan(&[1], &priority, &mut output), -1);
        assert_eq!(plan(&[2, 1], &priority, &mut output), -1);
        assert_eq!(plan(&[2], &priority, &mut output[..2]), -1);
        assert_eq!(&output, &[77; 8]);
        assert_eq!(
            unsafe {
                trureturing_source_catalog_v1(
                    std::ptr::null(),
                    1,
                    priority.as_ptr(),
                    1,
                    output.as_mut_ptr(),
                    8,
                )
            },
            -1
        );
    }

    #[test]
    fn plan_has_no_priority_count_limit_and_removes_all_stage_ids() {
        let mut priority = Vec::with_capacity(4096 * 6);
        for _ in 0..4096 {
            priority.extend_from_slice(&[3_u8, 15, 22, 3, 15, 23]);
        }
        let mut output = vec![0_i32; priority.len() + 5];
        let used = plan(&[1, 2], &priority, &mut output);
        assert_eq!(
            used,
            (5 + priority.iter().filter(|&&id| id != 3 && id != 15).count()) as i32
        );
        assert!(
            output[5..used as usize]
                .iter()
                .all(|&id| id != 3 && id != 15)
        );
        assert_eq!(&output[..5], &[0, 1, 2, 3, 15]);
    }

    #[test]
    fn stamp_preserves_descriptor_or_uses_override_severity() {
        let mut output = [0; 2];
        assert_eq!(
            unsafe { trureturing_stamp_v1(0, 2, -1, output.as_mut_ptr()) },
            0
        );
        assert_eq!(output, [0, 2]);
        assert_eq!(
            unsafe { trureturing_stamp_v1(0, 2, 1, output.as_mut_ptr()) },
            0
        );
        assert_eq!(output, [2, 1]);
        assert_eq!(
            unsafe { trureturing_stamp_v1(2, 1, 0, output.as_mut_ptr()) },
            0
        );
        assert_eq!(output, [1, 0]);
    }

    #[test]
    fn stamp_rejects_invalid_enums_and_output() {
        let mut output = [0; 2];
        for (severity, effect, override_effect) in [(3, 0, -1), (0, 3, -1), (0, 0, -2), (0, 0, 3)] {
            assert_eq!(
                unsafe {
                    trureturing_stamp_v1(severity, effect, override_effect, output.as_mut_ptr())
                },
                -1
            );
        }
        assert_eq!(
            unsafe { trureturing_stamp_v1(0, 0, -1, std::ptr::null_mut()) },
            -1
        );
    }
}
