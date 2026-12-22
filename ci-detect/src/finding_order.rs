use crate::policy::finding;
use std::{mem, ptr, slice};

pub(crate) fn valid_span<T>(data: *const T, len: usize) -> bool {
    !data.is_null()
        && data.is_aligned()
        && len <= isize::MAX as usize / mem::size_of::<T>()
        && data.addr().checked_add(len * mem::size_of::<T>()).is_some()
}

/// # Safety
/// Pin both input tables and each UTF-16 buffer for the entire call. Each
/// input span must be readable in one allocation. The caller supplies a
/// disjoint writable output buffer for capacity indices. No pointer escapes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_finding_order_v1(
    mode: u32,
    data: *const *const u16,
    lengths: *const i32,
    count: i32,
    out: *mut i32,
    capacity: i32,
) -> i32 {
    if mode > 1 || count < 0 || capacity < 0 {
        return -1;
    }
    if count == 0 {
        return 0;
    }
    let count = count as usize;
    if !valid_span(data, count)
        || !valid_span(lengths, count)
        || (capacity > 0 && !valid_span(out, capacity as usize))
    {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: The caller pins count entries in each checked input table.
        let (pointers, sizes) = unsafe {
            (
                slice::from_raw_parts(data, count),
                slice::from_raw_parts(lengths, count),
            )
        };
        let mut paths = Vec::with_capacity(count);
        let mut kinds = Vec::with_capacity(count);
        for (&pointer, &size) in pointers.iter().zip(sizes) {
            if size < 0 || !valid_span(pointer, size as usize) {
                return -1;
            }
            // SAFETY: Each pinned path is borrowed separately for its own length.
            let units = unsafe { slice::from_raw_parts(pointer, size as usize) };
            paths.push(units);
            kinds.push(if mode == 1 {
                crate::gid::blueprint_file(&String::from_utf16_lossy(units))
            } else {
                0
            });
        }
        let mut indices = finding::select(mode, &kinds);
        if indices.len() > capacity as usize {
            return -1;
        }
        // Stable OrderBy uses the original units even for unpaired surrogates.
        indices.sort_by(|&a, &b| finding::ordinal(paths[a as usize], paths[b as usize]).cmp(&0));
        if !indices.is_empty() {
            // SAFETY: The complete result fits the checked, disjoint caller buffer.
            unsafe { ptr::copy_nonoverlapping(indices.as_ptr(), out, indices.len()) };
        }
        i32::try_from(indices.len()).unwrap_or(-1)
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(value: &str) -> Vec<u16> {
        value.encode_utf16().collect()
    }

    fn call(mode: u32, values: &[&[u16]], output: &mut [i32]) -> i32 {
        let pointers: Vec<_> = values.iter().map(|value| value.as_ptr()).collect();
        let lengths: Vec<_> = values.iter().map(|value| value.len() as i32).collect();
        unsafe {
            trureturing_finding_order_v1(
                mode,
                pointers.as_ptr(),
                lengths.as_ptr(),
                values.len() as i32,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    }

    #[test]
    fn mode_zero_uses_utf16_ordinal_and_stable_ties() {
        let values = [units("z"), units("A"), units("𐀀"), units("A")];
        let refs: Vec<_> = values.iter().map(Vec::as_slice).collect();
        let mut output = [0; 4];
        assert_eq!(call(0, &refs, &mut output), 4);
        assert_eq!(output, [1, 3, 0, 2]);
    }

    #[test]
    fn mode_one_keeps_only_direct_projects() {
        let values = [
            units("Blueprint/Z.csproj"),
            units("Blueprint/Program.cs"),
            units("Blueprint/A.csproj"),
            units("Blueprint/D5/A.csproj"),
        ];
        let refs: Vec<_> = values.iter().map(Vec::as_slice).collect();
        let mut output = [0; 4];
        assert_eq!(call(1, &refs, &mut output), 2);
        assert_eq!(&output[..2], &[2, 0]);
    }

    #[test]
    fn malformed_requests_and_limits_return_minus_one() {
        let value = units("A");
        let pointers = [value.as_ptr()];
        let lengths = [1_i32];
        let mut output = [0_i32];
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    2,
                    pointers.as_ptr(),
                    lengths.as_ptr(),
                    1,
                    output.as_mut_ptr(),
                    1,
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                    std::ptr::null_mut(),
                    0,
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    0,
                    pointers.as_ptr(),
                    lengths.as_ptr(),
                    1,
                    output.as_mut_ptr(),
                    0,
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                )
            },
            0
        );
    }

    #[test]
    fn repeated_short_paths_have_no_aggregate_limit() {
        let path = units("Blueprint/A.csproj");
        let count = (1 << 20) + 1;
        assert!(path.len() * count > 16 << 20);
        let refs = vec![path.as_slice(); count];
        let mut output = vec![-1; count];
        assert_eq!(call(0, &refs, &mut output), count as i32);
        assert!(output.iter().copied().eq(0..count as i32));
    }
}
