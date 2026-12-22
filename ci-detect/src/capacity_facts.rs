use crate::policy;
use indexmap::IndexMap;
use std::collections::HashSet;

pub(crate) fn structural_exclusion(path: &str) -> bool {
    policy::structural_exclusion(
        path.starts_with("docs/develop/"),
        path == "lake-manifest.json",
        path == "Meta/BACKFILL.yaml",
        path.starts_with("Meta/Digestion/backfill/")
            || path.starts_with("Meta/Digestion/atoms/sha256/"),
        path.starts_with("Golden/Frozen/state/"),
        path.starts_with("Blueprint/"),
        path.ends_with(".md"),
    )
}

pub(crate) fn problem_dossier(path: &str) -> bool {
    // The original regex ends in '$', which accepts a single terminal LF.
    path.strip_suffix('\n')
        .unwrap_or(path)
        .strip_prefix("Problems/")
        .and_then(|s| s.strip_suffix(".md"))
        .is_some_and(|s| {
            s.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

pub(crate) fn exclusions(units: &[u16]) -> u32 {
    // Only ASCII patterns are compared here. Grouping uses the original UTF-16.
    let path = String::from_utf16_lossy(units);
    let structural = structural_exclusion(&path);
    let dossier = problem_dossier(&path);
    let extension = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    let library = path.starts_with("Library/") && extension.eq_ignore_ascii_case("md");
    let data = matches!(
        extension.to_ascii_lowercase().as_str(),
        "json"
            | "jsonl"
            | "ndjson"
            | "json5"
            | "jsonc"
            | "yaml"
            | "yml"
            | "toml"
            | "csv"
            | "tsv"
            | "xml"
            | "trx"
            | "b64"
    );
    policy::capacity_exclusions(structural, dossier, library, path == "CLAUDE.md", data)
}

/// # Safety
/// The caller pins exactly len readable UTF-16 units for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_capacity_fact_v1(op: u32, data: *const u16, len: i32) -> i32 {
    if data.is_null() || !data.is_aligned() || len < 0 {
        return -1;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| match op {
        0 => exclusions(units) as i32,
        1 => i32::try_from(policy::artifact_lines(units)).unwrap_or(-1),
        _ => -1,
    })
    .unwrap_or(-1)
}

#[derive(Default)]
pub(crate) struct Directory {
    first: usize,
    parent: Option<usize>,
    pub(crate) count: usize,
    pub(crate) present: Vec<bool>,
}

pub(crate) fn groups<'a>(
    current: &[&'a [u16]],
    baseline: Option<&[&[u16]]>,
    audit: bool,
) -> IndexMap<&'a [u16], Directory> {
    let baseline = baseline.map(|paths| paths.iter().copied().collect::<HashSet<_>>());
    let mut seen = HashSet::new();
    let mut groups = IndexMap::new();
    for (first, &path) in current.iter().enumerate() {
        let excluded = exclusions(path) & 1 != 0;
        if !policy::count_member(excluded, audit, !audit && !seen.insert(path)) {
            continue;
        }
        let parent = path.iter().rposition(|&unit| unit == 47);
        let key = parent.map_or(&[46u16][..], |end| &path[..end]);
        let group = groups.entry(key).or_insert_with(|| Directory {
            first,
            parent,
            ..Default::default()
        });
        group.count += 1;
        if let Some(baseline) = &baseline {
            group.present.push(baseline.contains(path));
        }
    }
    if audit {
        groups.sort_keys();
    }
    groups
}

fn directories(paths: &[&[u16]], current: usize, mode: u32, out: &mut [i32]) -> Option<i32> {
    if current > paths.len() || mode > 2 || (mode != 1 && current != paths.len()) {
        return None;
    }
    let groups = groups(
        &paths[..current],
        (mode == 1).then_some(&paths[current..]),
        mode == 2,
    );
    let mut used = 0;
    for row in groups.into_values() {
        out[used] = row.first as i32;
        out[used + 1] = row.parent.map_or(-1, |end| end as i32);
        out[used + 2] = row.count as i32;
        used += 3;
        for present in row.present {
            out[used] = i32::from(present);
            used += 1;
        }
    }
    i32::try_from(used).ok()
}

/// Modes 0, 1 and 2 are current, protected delta and audit. The caller appends
/// baseline paths after current paths. Each output row names a representative
/// input, parent length (-1 for root), count and, for delta, one bit per member.
/// # Safety
/// Both input arrays have n readable entries. Each path is pinned for its
/// stated UTF-16 length. The initialized output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_capacity_directories_v2(
    mode: u32,
    data: *const *const u16,
    lengths: *const i32,
    n: i32,
    current: i32,
    output: *mut i32,
    capacity: i32,
) -> i32 {
    if data.is_null()
        || !data.is_aligned()
        || lengths.is_null()
        || !lengths.is_aligned()
        || n <= 0
        || current <= 0
        || output.is_null()
        || !output.is_aligned()
        || capacity / 4 < current
    {
        return -1;
    }
    let input = unsafe { std::slice::from_raw_parts(data, n as usize) };
    let sizes = unsafe { std::slice::from_raw_parts(lengths, n as usize) };
    let out = unsafe { std::slice::from_raw_parts_mut(output, capacity as usize) };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut paths = Vec::with_capacity(input.len());
        for (&ptr, &len) in input.iter().zip(sizes) {
            if ptr.is_null() || !ptr.is_aligned() || len < 0 {
                return None;
            }
            paths.push(unsafe { std::slice::from_raw_parts(ptr, len as usize) });
        }
        directories(&paths, current as usize, mode, out)
    }))
    .ok()
    .flatten()
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(op: u32, value: &str) -> i32 {
        let data: Vec<_> = value.encode_utf16().collect();
        unsafe { trureturing_capacity_fact_v1(op, data.as_ptr(), data.len() as i32) }
    }

    #[test]
    fn only_lf_terminates_a_line() {
        for (text, count) in [
            ("", 1),
            ("\n", 1),
            ("\r", 1),
            ("a\r\nb\r", 2),
            ("\n\n", 2),
            ("a\0\nb\n", 2),
            ("a\u{2028}b", 1),
        ] {
            assert_eq!(fact(1, text), count);
        }
    }

    #[test]
    fn occupancy_and_line_waivers_are_independent() {
        for path in [
            "docs/develop/x",
            "lake-manifest.json",
            "Meta/BACKFILL.yaml",
            "Meta/Digestion/backfill/x",
            "Meta/Digestion/atoms/sha256/y",
            "Golden/Frozen/state/a",
            "Blueprint/a.md",
        ] {
            assert_eq!(fact(0, path), 3, "{path}");
        }
        for path in ["Problems/a.md", "Problems/a-7b.md\n"] {
            assert_eq!(fact(0, path), 1, "{path}");
        }
        for path in [
            "CLAUDE.md",
            "Library/a.MD",
            "Library/sub/b.md",
            ".JSON",
            "x.YML",
            "a.jsonl.xz.B64",
        ] {
            assert_eq!(fact(0, path), 2, "{path}");
        }
        for path in [
            "Problems/a.md\r\n",
            "Problems/a.md\n\n",
            "Problems/A.md",
            "Problems/-.md",
            "Problems/a--c.md",
            "Problems/sub/a.md",
            "Blueprint/a.MD",
            "Library/a.md.txt",
            "CLAUDE.MD",
            "docs/developer/x",
            "Golden/Frozen/stateful/a",
            "file.json/abc",
        ] {
            assert_eq!(fact(0, path), 0, "{path}");
        }
    }

    fn rows(names: &[&str], current: usize, mode: u32) -> Vec<i32> {
        let units: Vec<Vec<_>> = names.iter().map(|p| p.encode_utf16().collect()).collect();
        let data: Vec<_> = units.iter().map(|p| p.as_ptr()).collect();
        let sizes: Vec<_> = names
            .iter()
            .map(|p| p.encode_utf16().count() as i32)
            .collect();
        let mut out = vec![0; 4 * current];
        let used = unsafe {
            trureturing_capacity_directories_v2(
                mode,
                data.as_ptr(),
                sizes.as_ptr(),
                sizes.len() as i32,
                current as i32,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        out.truncate(used.try_into().unwrap());
        out
    }

    #[test]
    fn protected_membership_uses_full_paths_and_first_occurrence_order() {
        let files = [
            "z/a",
            "a",
            "z/a",
            "z/b",
            "z/q/a",
            "Problems/a.md",
            "a",
            "z/b",
            "z/q/A",
        ];
        assert_eq!(rows(&files[..6], 6, 0), [0, 1, 2, 1, -1, 1, 4, 3, 1]);
        assert_eq!(rows(&files, 6, 1), [0, 1, 2, 0, 1, 1, -1, 1, 1, 4, 3, 1, 0]);
        assert!(rows(&["Blueprint/a.md"], 1, 1).is_empty());
    }

    #[test]
    fn audit_keeps_repeats_and_orders_utf16_units() {
        let paths = [
            "\u{e000}/a",
            "\u{10000}/a",
            "a",
            "a",
            "Problems/a.md",
            "Library/a.md",
        ];
        assert_eq!(rows(&paths, 6, 2), [2, -1, 2, 5, 7, 1, 1, 2, 1, 0, 1, 1]);
    }

    #[test]
    fn invalid_buffers_and_modes_are_rejected() {
        let mut output = [0; 4];
        assert_eq!(fact(2, "x"), -1);
        assert_eq!(
            unsafe { trureturing_capacity_fact_v1(0, std::ptr::null(), 0) },
            -1
        );
        let path = [97u16];
        for (mode, len, cap) in [(3, 1, 4), (1, -1, 4), (0, 0, 4), (2, 1, 3)] {
            let ptr = if len == 0 {
                std::ptr::null()
            } else {
                path.as_ptr()
            };
            assert_eq!(
                unsafe {
                    trureturing_capacity_directories_v2(
                        mode,
                        [ptr].as_ptr(),
                        [len].as_ptr(),
                        1,
                        1,
                        output.as_mut_ptr(),
                        cap,
                    )
                },
                -1
            );
        }
    }
}
