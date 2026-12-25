use crate::finding_order::valid_span;
use crate::policy::dispatch;

/// # Safety
/// The pinned ID arrays must each be readable for the given byte count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_rule_catalog_v1(
    expected: *const u8,
    expected_count: i32,
    supplied: *const u8,
    supplied_count: i32,
) -> i32 {
    let copy = |ptr: *const u8, count: i32| {
        if count == 0 {
            return Some(Vec::new());
        }
        if count < 0 || !valid_span(ptr, count as usize) {
            return None;
        }
        let mut ids = unsafe { std::slice::from_raw_parts(ptr, count as usize) }.to_vec();
        ids.sort_unstable();
        Some(ids)
    };
    match (
        copy(expected, expected_count),
        copy(supplied, supplied_count),
    ) {
        (Some(left), Some(right)) => i32::from(dispatch::exact(&left, &right)),
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_rule_phases_v1(
    include_current: u8,
    selected: u8,
    current: u8,
    delta: u8,
    has_delta: u8,
    recheck: u8,
    changed: u8,
) -> i32 {
    if include_current | selected | current | delta | has_delta | recheck | changed > 1 {
        return -1;
    }
    dispatch::phases(
        include_current != 0,
        selected != 0,
        current != 0,
        delta != 0,
        has_delta != 0,
        recheck != 0,
        changed != 0,
    )
}

#[test]
fn catalog_compares_exact_permutations_without_moving_priorities() {
    let check = |a: &[u8], b: &[u8]| unsafe {
        trureturing_rule_catalog_v1(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32)
    };
    assert_eq!(check(&[], &[]), 1);
    assert_eq!(check(&[3, 15, 22], &[22, 3, 15]), 1);
    assert_eq!(check(&[1, 2], &[1]), 0);
    assert_eq!(check(&[1, 2], &[1, 3]), 0);
    assert_eq!(check(&[1, 2], &[1, 1]), 0);
    assert_eq!(check(&[1, 1], &[1, 1]), 0);
    assert_eq!(
        unsafe { trureturing_rule_catalog_v1(std::ptr::null(), 1, std::ptr::null(), 0) },
        -1
    );
}

#[test]
fn phases_preserve_short_circuit_and_mixed_predicates() {
    for n in 0..128u8 {
        let [
            include,
            selected,
            current,
            delta,
            has_delta,
            recheck,
            changed,
        ] = std::array::from_fn(|i| (n >> i) & 1);
        let plan = trureturing_rule_phases_v1(
            include, selected, current, delta, has_delta, recheck, changed,
        );
        for affected in [false, true] {
            let skip = include == 1 && selected == 0;
            let forced = recheck == 1 && changed == 1;
            let eligible = !skip && delta == 1 && has_delta == 1;
            assert_eq!(plan & 1 != 0, !skip && include == 1 && current == 1);
            assert_eq!(plan & 4 != 0, eligible && !forced);
            assert_eq!(
                plan & 2 != 0 || (plan & 4 != 0 && affected),
                eligible && (forced || affected)
            );
        }
    }
    assert_eq!(trureturing_rule_phases_v1(1, 2, 0, 1, 0, 1, 0), -1);
}
