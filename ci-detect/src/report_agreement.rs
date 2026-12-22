use crate::policy;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

// The outer call visits the manifest. Capture re-enters this driver in
// bundle mode inside the owner's using scopes. No row, pointer or callback
// is retained between calls, including when verification or disposal fails.
pub(crate) fn drive(
    bundle: bool,
    artifacts: usize,
    targets: usize,
    changes: bool,
    mut perform: impl FnMut(policy::ScopedStep, i32) -> i32,
) -> Result<(), ()> {
    use policy::ScopedStep::*;
    let mut step = policy::scoped_start(bundle, artifacts, targets, changes);
    let mut index = 0;
    let mut limit = artifacts;
    let mut first = -1;
    loop {
        let argument = match step {
            Done => return Ok(()),
            Failed => return Err(()),
            Repeat => first,
            _ => i32::try_from(index).map_err(|_| ())?,
        };
        let reply = perform(step, argument);
        match step {
            Origins if reply >= 0 => limit = reply as usize,
            Digest => first = reply,
            _ => {}
        }
        (step, index) = policy::scoped_advance(step, index, limit, reply);
    }
}

/// The callback handles managed resources synchronously and returns -2 for
/// a captured exception. Only the outer pass can invoke report-agreement.
#[unsafe(no_mangle)]
pub extern "C" fn trureturing_scoped_reader_v1(
    bundle: i32,
    artifacts: i32,
    targets: i32,
    changes: i32,
    perform: Option<extern "C" fn(i32, i32) -> i32>,
) -> i32 {
    let Some(perform) = perform else { return -1 };
    if !matches!(bundle, 0 | 1)
        || !matches!(changes, 0 | 1)
        || artifacts < 0
        || targets < 0
        || (bundle == 1 && (artifacts != 0 || targets != 0 || changes != 0))
    {
        return -1;
    }
    match std::panic::catch_unwind(|| {
        drive(
            bundle == 1,
            artifacts as usize,
            targets as usize,
            changes == 1,
            |step, index| perform(step as i32, index),
        )
    }) {
        Ok(Ok(())) => 0,
        _ => -1,
    }
}

/// A prefix of -1 checks the normalized artifact list. Otherwise the prefix
/// contains the requested targets, followed by the roots from one bundle.
///
/// # Safety
/// Pin both tables and all UTF-16 names for the call. Each span must be
/// readable in a single allocation. No pointer escapes the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_scoped_inputs_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    prefix: i32,
) -> i32 {
    if count < 0 || prefix < -1 || prefix > count {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let Some(first) = (unsafe { first_indices(names, lengths, count as usize) }) else {
            return -1;
        };
        i32::from(if prefix == -1 {
            policy::scoped_artifacts_unique(&first)
        } else {
            policy::scoped_roots_allowed(&first, prefix as usize)
        })
    })
    .unwrap_or(-1)
}

// Both callers pin the name table and UTF-16 buffers until the indices are copied.
unsafe fn first_indices(
    names: *const *const u16,
    lengths: *const i32,
    count: usize,
) -> Option<Vec<usize>> {
    use crate::finding_order::valid_span;
    if count > 0 && (!valid_span(names, count) || !valid_span(lengths, count)) {
        return None;
    }
    ordinal_indices((0..count).map(|i| {
        let len = unsafe { *lengths.add(i) };
        let ptr = unsafe { *names.add(i) };
        if len < 0 || (len != 0 && !valid_span(ptr, len as usize)) {
            return None;
        }
        Some(if len == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(ptr, len as usize) }
        })
    }))
}

// Compare names as exact code units, including any trailing separator.
// The FFI adapter can also supply an invalid span, which stops the scan.
pub(crate) fn ordinal_indices<T: Ord>(
    names: impl ExactSizeIterator<Item = Option<T>>,
) -> Option<Vec<usize>> {
    let mut indexes = BTreeMap::new();
    let mut first = Vec::with_capacity(names.len());
    for (i, name) in names.enumerate() {
        first.push(*indexes.entry(name?).or_insert(i));
    }
    Some(first)
}

/// # Safety
/// The inputs are pinned as for trureturing_scoped_inputs_v1. Output is a
/// separate writable table of capacity i32 entries, one per incoming module.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_scoped_module_rows_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    previous: i32,
    output: *mut i32,
    capacity: i32,
) -> i32 {
    if previous < 0 || previous > count || capacity < count - previous {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let Some(first) = (unsafe { first_indices(names, lengths, count as usize) }) else {
            return -1;
        };
        let Some(rows) = policy::scoped_module_rows(&first, previous as usize) else {
            return -1;
        };
        if !rows.is_empty() {
            if !crate::finding_order::valid_span(output, rows.len()) {
                return -1;
            }
            unsafe { std::ptr::copy_nonoverlapping(rows.as_ptr(), output, rows.len()) };
        }
        rows.len() as i32
    })
    .unwrap_or(-1)
}

#[test]
fn scoped_rows_refer_to_first_ordinal_modules_and_preserve_incoming_order() {
    let check = |names: &[&[u16]], previous, output: &mut [i32]| {
        let pointers: Vec<_> = names.iter().map(|s| s.as_ptr()).collect();
        let sizes: Vec<_> = names.iter().map(|s| s.len() as i32).collect();
        unsafe {
            trureturing_scoped_module_rows_v1(
                pointers.as_ptr(),
                sizes.as_ptr(),
                names.len() as i32,
                previous,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    };
    let mut output = [42; 4];
    let non_bmp = &[0xd800, 0xdc00];
    assert_eq!(
        check(
            &[&[65], non_bmp, non_bmp, &[97], &[65], &[0xd800]],
            2,
            &mut output
        ),
        4
    );
    assert_eq!(output, [1, -1, 0, -1]);
    assert_eq!(check(&[], 0, &mut []), 0);
    assert_eq!(check(&[&[65]], 0, &mut []), -1);
    assert_eq!(check(&[], -1, &mut []), -1);
    assert_eq!(check(&[&[65], &[65]], 2, &mut output), -1);
    assert_eq!(check(&[&[65], &[65]], 0, &mut output), -1);
    assert_eq!(output, [1, -1, 0, -1]);
}

#[test]
fn scoped_inputs_keep_ordinal_artifacts_and_per_bundle_membership() {
    let check = |names: &[&[u16]], prefix| {
        let pointers: Vec<_> = names.iter().map(|s| s.as_ptr()).collect();
        let sizes: Vec<_> = names.iter().map(|s| s.len() as i32).collect();
        unsafe {
            trureturing_scoped_inputs_v1(
                pointers.as_ptr(),
                sizes.as_ptr(),
                names.len() as i32,
                prefix,
            )
        }
    };
    assert_eq!(check(&[], -1), 1);
    assert_eq!(check(&[&[65], &[97], &[65]], -1), 0);
    assert_eq!(check(&[&[65], &[97], &[0xd800], &[0xd801]], -1), 1);
    assert_eq!(check(&[], 0), 0);
    assert_eq!(check(&[&[65]], 1), 0);
    assert_eq!(check(&[&[65], &[66], &[66], &[66]], 2), 1);
    assert_eq!(check(&[&[65], &[65], &[97]], 1), 0);
    assert_eq!(check(&[&[65], &[]], 1), 0);
    assert_eq!(check(&[&[], &[]], 1), 1);
    assert_eq!(check(&[&[65]], -2), -1);
    assert_eq!(check(&[&[65]], 2), -1);
    assert_eq!(
        unsafe { trureturing_scoped_inputs_v1(std::ptr::null(), std::ptr::null(), 1, 0) },
        -1
    );
}

pub(crate) fn protected_paths_match<T: AsRef<[u16]>>(sets: [BTreeSet<T>; 2]) -> bool {
    let [expected, supplied] = sets.map(|set| {
        set.into_iter()
            .map(|path| {
                path.as_ref()
                    .iter()
                    .flat_map(|u| u.to_le_bytes())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    });
    policy::report_roots_equal(&expected, &supplied)
}

/// # Safety
/// Pin both tables and all individual UTF-16 paths for this call. Each
/// pointer must cover its declared length in one readable allocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_protected_paths_v1(
    paths: *const *const u16,
    lengths: *const i32,
    count: i32,
    split: i32,
) -> i32 {
    use crate::finding_order::valid_span;
    if split < 0 || split > count {
        return -1;
    }
    if count == 0 {
        return i32::from(policy::report_roots_equal(&[], &[]));
    }
    let count = count as usize;
    if !valid_span(paths, count) || !valid_span(lengths, count) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let paths = unsafe { std::slice::from_raw_parts(paths, count) };
        let lengths = unsafe { std::slice::from_raw_parts(lengths, count) };
        let mut sets = [BTreeSet::new(), BTreeSet::new()];
        for (i, (&ptr, &len)) in paths.iter().zip(lengths).enumerate() {
            if len <= 0 || !valid_span(ptr, len as usize) {
                return -1;
            }
            // Keep ordinal equality even for unpaired UTF-16 units.
            let units = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            sets[usize::from(i >= split as usize)].insert(units);
        }
        i32::from(protected_paths_match(sets))
    })
    .unwrap_or(-1)
}

#[test]
fn protected_delta_uses_exact_unordered_paths() {
    let compare = |rows: &[&[u16]], split| {
        let pointers: Vec<_> = rows.iter().map(|s| s.as_ptr()).collect();
        let sizes: Vec<_> = rows.iter().map(|s| s.len() as i32).collect();
        unsafe {
            trureturing_protected_paths_v1(
                pointers.as_ptr(),
                sizes.as_ptr(),
                rows.len() as i32,
                split,
            )
        }
    };
    assert_eq!(compare(&[], 0), 1);
    assert_eq!(compare(&[&[65], &[66], &[66], &[65]], 2), 1);
    assert_eq!(compare(&[&[65], &[97]], 1), 0);
    assert_eq!(compare(&[&[0xd800], &[0xd801]], 1), 0);
    assert_eq!(compare(&[&[65]], 1), 0);
    assert_eq!(compare(&[&[65]], 0), 0);
    assert_eq!(compare(&[&[65]], 2), -1);
    assert_eq!(compare(&[&[]], 0), -1);
    assert_eq!(compare(&[], -1), -1);
    assert_eq!(
        unsafe { trureturing_protected_paths_v1(std::ptr::null(), std::ptr::null(), 1, 0) },
        -1
    );
}

/// # Safety
/// The caller supplies len pinned UTF-16 units for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_path_manifest_v1(data: *const u16, len: i32) -> u32 {
    if len == 0 {
        return policy::path_manifest(&[]);
    }
    if len < 0 || data.is_null() || !data.is_aligned() {
        return u32::MAX;
    }
    policy::path_manifest(unsafe { std::slice::from_raw_parts(data, len as usize) })
}

#[test]
fn manifest_checks_termination_before_empty_fields() {
    for (value, expected) in [
        ("", 0),
        ("a\0a\0", 0),
        ("\u{1f680}\0", 0),
        ("\n\0", 0),
        ("a", 1),
        ("\0a", 1),
        ("a\0\0b", 1),
        ("\0", 2),
        ("a\0\0", 2),
    ] {
        let units: Vec<_> = value.encode_utf16().collect();
        assert_eq!(
            unsafe { trureturing_path_manifest_v1(units.as_ptr(), units.len() as i32) },
            expected
        );
    }
    assert_eq!(
        unsafe { trureturing_path_manifest_v1(std::ptr::null(), 1) },
        u32::MAX
    );
    assert_eq!(
        unsafe { trureturing_path_manifest_v1(std::ptr::null(), 0) },
        0
    );
    assert_eq!(unsafe { trureturing_path_manifest_v1(&0, -1) }, u32::MAX);
}

#[derive(Deserialize, serde::Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub(crate) requested: BTreeSet<String>,
    pub(crate) observed: BTreeSet<String>,
    pub(crate) repeated: Vec<[String; 3]>,
}

fn names(set: &BTreeSet<String>) -> Vec<Vec<u8>> {
    set.iter().map(|s| s.as_bytes().to_vec()).collect()
}

impl Request {
    pub fn check(&self) -> crate::Result<()> {
        for [path, first, next] in &self.repeated {
            if !policy::report_bytes_equal(first.as_bytes(), next.as_bytes()) {
                return Err(format!("scoped reports disagree on {path}").into());
            }
        }
        if !policy::report_roots_equal(&names(&self.requested), &names(&self.observed)) {
            let unexpected = self
                .observed
                .difference(&self.requested)
                .collect::<Vec<_>>();
            if !unexpected.is_empty() {
                return Err("unexpected roots in scoped Lean report".into());
            }
            let mut missing: Vec<_> = self.requested.difference(&self.observed).cloned().collect();
            missing.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            return Err(format!(
                "scoped Lean report is missing roots: {}",
                missing.join(", ")
            )
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Replay a successful trace and each prefix ending in a callback error.
    fn check_reader(
        bundle: bool,
        artifacts: usize,
        targets: usize,
        changes: bool,
        trace: &[(policy::ScopedStep, i32, i32)],
    ) {
        for stop in 0..=trace.len() {
            let mut calls = 0;
            let result = drive(bundle, artifacts, targets, changes, |step, index| {
                let (expected, argument, reply) = trace[calls];
                assert_eq!((step as i32, index), (expected as i32, argument));
                calls += 1;
                if calls == stop + 1 { -2 } else { reply }
            });
            assert_eq!(result.is_ok(), stop == trace.len());
            assert_eq!(calls, (stop + 1).min(trace.len()));
        }
    }

    #[test]
    fn scoped_reader_projects_once_and_checks_agreement_only_after_all_captures() {
        use policy::ScopedStep::*;
        let trace = [
            (Project, 0, 0),
            (Workspace, 0, 0),
            (Capture, 0, 0),
            (Workspace, 1, 0),
            (Capture, 1, 0),
            (Workspace, 2, 0),
            (Capture, 2, 0),
            (Agreement, 0, 0),
        ];
        check_reader(false, 3, 2, true, &trace);
        check_reader(false, 3, 0, false, &trace[1..]);
        check_reader(false, 0, 2, true, &trace[7..]);
        check_reader(false, 0, 0, true, &[]);
    }

    #[test]
    fn scoped_reader_verifies_before_observing_and_repeats_first_row_indices() {
        use policy::ScopedStep::*;
        let mut trace = [
            (Roots, 0, 0),
            (Load, 0, 0),
            (Verify, 0, 0),
            (Observe, 0, 0),
            (Origins, 0, 3),
            (Digest, 0, -1),
            (Retain, 0, 0),
            (Digest, 1, 5),
            (Repeat, 5, 0),
            (Digest, 2, 0),
            (Repeat, 0, 0),
        ];
        check_reader(true, 0, 0, false, &trace);
        trace[4].2 = 0;
        check_reader(true, 0, 0, false, &trace[..5]);
    }

    #[test]
    fn scoped_reader_rejects_invalid_call_and_unexpected_callback_status() {
        extern "C" fn ok(_: i32, _: i32) -> i32 {
            0
        }
        assert_eq!(trureturing_scoped_reader_v1(0, 0, 0, 0, None), -1);
        assert_eq!(trureturing_scoped_reader_v1(0, -1, 0, 0, Some(ok)), -1);
        assert_eq!(trureturing_scoped_reader_v1(1, 1, 0, 0, Some(ok)), -1);
        assert_eq!(trureturing_scoped_reader_v1(1, 0, 0, 0, Some(ok)), 0);
        for reply in [-1, 1] {
            assert!(drive(false, 1, 1, false, |_, _| reply).is_err());
        }
    }

    #[test]
    fn shared_roots_and_modules_must_agree() {
        let mut request: Request = serde_json::from_str(
            r#"{"requested":["B","A"],"observed":["A","B","A"],"repeated":[["D.lean","abc","abc"]]}"#,
        )
        .unwrap();
        request.check().unwrap();
        request.repeated[0][2] = "abd".to_string();
        assert_eq!(
            request.check().unwrap_err().to_string(),
            "scoped reports disagree on D.lean"
        );
        request.repeated[0][2] = "ab".to_string();
        assert!(request.check().is_err());
    }

    #[test]
    fn exact_union_including_empty_and_same_size_replacement() {
        let mut request: Request =
            serde_json::from_str(r#"{"requested":[],"observed":[],"repeated":[]}"#).unwrap();
        request.check().unwrap();
        request.requested.insert("A".into());
        assert_eq!(
            request.check().unwrap_err().to_string(),
            "scoped Lean report is missing roots: A"
        );
        request.observed.insert("B".into());
        assert!(request.check().is_err());
        request.observed.insert("A".into());
        assert!(request.check().is_err());
    }
}
