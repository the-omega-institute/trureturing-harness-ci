use crate::policy::{self, EvidenceScope};

const INVALID: u32 = u32::MAX;
const EXACT: u32 = 1;
const TRUTH: u32 = 2;
const CONTENT: u32 = 4;
const LEAN: u32 = 8;
const LEAN_BUILD: u32 = 16;
const COMMITTED: u32 = 32;

fn repository_entry(path: &str, count: usize, flags: u32) -> u32 {
    if flags > 63 || (count != 1 && flags != 0) {
        return INVALID;
    }
    let report = path.strip_prefix("docs/reports/");
    let text = report.is_some_and(|relative| relative.ends_with(".txt"));
    let notice = text && {
        let leaf = path.rsplit('/').next().unwrap().to_ascii_uppercase();
        leaf.contains("LICENSE") || leaf.contains("NOTICE")
    };
    let registration = policy::filemap_registration(
        path.starts_with("experiments/") || path.starts_with("Evidence/D5/experiments/"),
        report.is_some(),
        report == Some("README.md"),
        report.is_some_and(|r| r.starts_with("licenses/") && r.ends_with(".md")),
        text,
        notice,
        count,
    );
    let exact = flags & EXACT != 0;
    let required =
        policy::filemap_exact_entry(!path.contains('/'), path.starts_with("agents/"), exact);
    let strict = path.starts_with("strict/");
    let valid_source = policy::filemap_strict_source(
        path.ends_with(".lean"),
        flags & TRUTH != 0,
        flags & CONTENT != 0,
        flags & LEAN != 0,
        flags & LEAN_BUILD != 0,
        flags & COMMITTED != 0,
    );
    let coordinate = [
        "D5/",
        "Blueprint/",
        "Evidence/",
        "Library/",
        "Papers/",
        "Chronicle/",
        "Meta/Digestion/",
        "Golden/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || (path.starts_with("Reg/")
            && !matches!(path, "Reg/lakefile.toml" | "Reg/lake-manifest.json"));
    policy::repository_entry(
        registration,
        required,
        strict,
        valid_source,
        exact,
        coordinate,
    )
}

fn evaluate(operation: u32, value: &str, count: usize, flags: u32) -> u32 {
    match operation {
        0 => repository_entry(value, count, flags),
        1 | 2 if count == 0 && flags == 0 => {
            u32::from(policy::coordinate_segment(value.as_bytes(), operation == 2))
        }
        3 if flags <= 1 => match policy::evidence_scope(
            count,
            value == "experiments",
            value == "kernels",
            matches!(value, "X_Assumptions" | "X_Certificates" | "X_Frontier"),
            flags == 1,
        ) {
            EvidenceScope::Invalid => 0,
            EvidenceScope::Experiments => 1,
            EvidenceScope::Kernels => 2,
            EvidenceScope::Special => 3,
            EvidenceScope::Formal => 4,
        },
        _ => INVALID,
    }
}

/// # Safety
/// The caller pins a UTF-16 string with exactly `len` readable units during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_coordinates_v1(
    operation: u32,
    data: *const u16,
    len: i32,
    count: i32,
    flags: u32,
) -> u32 {
    if data.is_null() || !data.is_aligned() || len < 0 || count < 0 {
        return INVALID;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| {
        String::from_utf16(units).map_or(INVALID, |value| {
            evaluate(operation, &value, count as usize, flags)
        })
    })
    .unwrap_or(INVALID)
}

/// # Safety
/// Both strings must remain pinned with their indicated UTF-16 lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_bootstrap_match_v1(
    path: *const u16,
    len: i32,
    pattern: *const u16,
    size: i32,
    kind: u32,
    comparison: u32,
) -> u32 {
    if path.is_null()
        || !path.is_aligned()
        || len < 0
        || pattern.is_null()
        || !pattern.is_aligned()
        || size < 0
        || kind > 3
        || comparison > 1
    {
        return INVALID;
    }
    let path = unsafe { std::slice::from_raw_parts(path, len as usize) };
    let pattern = unsafe { std::slice::from_raw_parts(pattern, size as usize) };
    if comparison == 1 && pattern.iter().any(|&unit| unit > 127) {
        return INVALID;
    }
    u32::from(policy::bootstrap::matches(
        path,
        pattern,
        kind,
        comparison == 1,
    ))
}

// Flags encode already-observed lookup results, not the authorization decision.
#[unsafe(no_mangle)]
pub extern "C" fn trureturing_target_policy_v1(
    operation: u32,
    depth: i32,
    flags: u32,
    parsed: i32,
    registered: i32,
) -> u32 {
    if depth < 0 {
        return INVALID;
    }
    let depth = depth as usize;
    let first = flags & 1 != 0;
    let second = flags & 2 != 0;
    let third = flags & 4 != 0;
    match operation {
        0 if flags <= 3 => u32::from(policy::target::controlled(
            depth, first, second, parsed, registered,
        )),
        1 if flags <= 1 => u32::from(policy::target::library(depth, first)),
        2 if flags <= 7 => u32::from(policy::target::formal(first, second, third)),
        3 if flags <= 15 => policy::target::evidence(first, second, third, flags & 8 != 0),
        _ => INVALID,
    }
}

/// # Safety
/// The source catalog pins the changed path as `len` readable UTF-16 units.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_source_impact_v1(
    data: *const u16,
    len: i32,
    previous: u32,
    registered: u32,
) -> u32 {
    if data.is_null() || !data.is_aligned() || len < 0 || previous > 3 || registered > 1 {
        return INVALID;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    // All literals are ASCII. A non-ASCII unit cannot match any literal,
    // including an unpaired surrogate in an otherwise matching path.
    std::panic::catch_unwind(|| {
        let path = String::from_utf16_lossy(units);
        policy::source_impact(
            previous,
            registered == 1,
            path == "tools/StrataLint.Engine/StrataLint.Engine.csproj",
            path.starts_with("tools/StrataLint.Engine/Rules/"),
            path.ends_with(".cs"),
            matches!(
                path.as_str(),
                "tools/StrataLint.Engine/Authorization/HeartsAuthorizationLedger.cs"
                    | "tools/StrataLint.Engine/Coordinates/RepositoryPathPolicy.cs"
                    | "tools/StrataLint.Engine/Coordinates/RepositoryPathPolicy.Paths.cs"
            ),
            crate::capacity_facts::structural_exclusion(&path),
        )
    })
    .unwrap_or(INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bootstrap(path: &[u16], pattern: &[u16], kind: u32, comparison: u32) -> u32 {
        unsafe {
            trureturing_bootstrap_match_v1(
                path.as_ptr(),
                path.len() as i32,
                pattern.as_ptr(),
                pattern.len() as i32,
                kind,
                comparison,
            )
        }
    }

    #[test]
    fn bootstrap_preserves_utf16_boundaries_and_comparison_modes() {
        let path = [0xd800, 0, 65, 66, 65];
        for (pattern, expected) in [
            (&path[..], [1, 1, 1, 1]),
            (&path[..2], [0, 1, 0, 1]),
            (&path[2..4], [0, 0, 0, 1]),
            (&path[3..], [0, 0, 1, 1]),
            (&path[..0], [0, 1, 1, 1]),
        ] {
            for (kind, hit) in expected.into_iter().enumerate() {
                assert_eq!(bootstrap(&path, pattern, kind as u32, 0), hit);
            }
        }
        assert_eq!(bootstrap(&path, &[98, 97], 2, 0), 0);
        assert_eq!(bootstrap(&path, &[98, 97], 2, 1), 1);
        assert_eq!(bootstrap(&[0x131], &[73], 0, 1), 0);
        assert_eq!(bootstrap(&[], &path, 3, 0), 0);
    }

    #[test]
    fn bootstrap_rejects_invalid_inputs_separately_from_a_miss() {
        assert_eq!(bootstrap(&[], &[], 4, 0), INVALID);
        assert_eq!(bootstrap(&[], &[], 0, 2), INVALID);
        assert_eq!(bootstrap(&[], &[128], 1, 1), INVALID);
        let p = [65u16];
        unsafe {
            assert_eq!(
                trureturing_bootstrap_match_v1(p.as_ptr(), -1, p.as_ptr(), 1, 0, 0),
                INVALID
            );
            assert_eq!(
                trureturing_bootstrap_match_v1(p.as_ptr(), 1, std::ptr::null(), 0, 0, 0),
                INVALID
            );
        }
    }

    fn impact(path: &str, previous: u32, registered: bool) -> u32 {
        let units: Vec<_> = path.encode_utf16().collect();
        unsafe {
            trureturing_source_impact_v1(
                units.as_ptr(),
                units.len() as i32,
                previous,
                registered.into(),
            )
        }
    }

    #[test]
    fn source_impact_uses_structural_exclusions_only() {
        for path in [
            "docs/develop/x",
            "lake-manifest.json",
            "Meta/BACKFILL.yaml",
            "Meta/Digestion/backfill/x",
            "Meta/Digestion/atoms/sha256/x",
            "Golden/Frozen/state/D5/a.lean.json",
            "Blueprint/a/b.md",
        ] {
            assert_eq!(impact(path, 0, false), 0, "{path}");
            assert_eq!(impact(path, 0, true), 1, "{path}");
            assert_eq!(impact(path, 2, true), 3, "{path}");
        }
        for path in [
            "Problems/a-b.md",
            "Library/A.MD",
            "Blueprint/x.MD",
            "Blueprint/x.md.cs",
            "docs/developer/x",
            "lake-manifest.json.old",
            "Meta/backfill.yaml",
            "Meta/Digestion/atoms/x",
            "Golden/Frozen/stateful/x",
            "tools/StrataLint.Engine/Other.cs",
            "tools/StrataLint.Engine/Rules/x.CS",
        ] {
            assert_eq!(impact(path, 0, false), 2, "{path}");
            assert_eq!(impact(path, 0, true), 3, "{path}");
        }
    }

    #[test]
    fn implementation_and_capacity_accumulate_across_distinct_changes() {
        for path in [
            "tools/StrataLint.Engine/StrataLint.Engine.csproj",
            "tools/StrataLint.Engine/Rules/nested/x.cs",
            "tools/StrataLint.Engine/Authorization/HeartsAuthorizationLedger.cs",
            "tools/StrataLint.Engine/Coordinates/RepositoryPathPolicy.cs",
            "tools/StrataLint.Engine/Coordinates/RepositoryPathPolicy.Paths.cs",
        ] {
            assert_eq!(impact(path, 0, false), 3, "{path}");
        }
        for mask in 0..=3 {
            assert_eq!(impact("Blueprint/a.md", mask, false), mask);
            assert_eq!(impact("README.md", mask, false), mask | 2);
            assert_eq!(impact("lake-manifest.json", mask, true), mask | 1);
        }
        assert_eq!(impact("README.md", 4, false), INVALID);
        assert_eq!(
            unsafe { trureturing_source_impact_v1(std::ptr::null(), 0, 0, 0) },
            INVALID
        );
    }

    #[test]
    fn target_permissions_require_registration_and_preserve_scope_order() {
        let decide = trureturing_target_policy_v1;
        for depth in 0..=4 {
            for flags in 0..4 {
                assert_eq!(
                    decide(0, depth, flags, 0, 0),
                    u32::from(depth >= 3 && flags == 3)
                );
                assert_eq!(decide(0, depth, flags, 0, 1), 0);
            }
            assert_eq!(decide(1, depth, 0, 0, 0), u32::from(depth == 1));
            assert_eq!(
                decide(1, depth, 1, 0, 0),
                u32::from(depth == 1 || depth == 2)
            );
        }
        for flags in 0..8 {
            assert_eq!(decide(2, 0, flags, 0, 0), u32::from(flags != 3));
        }
        for flags in 0..16 {
            let expected = match flags {
                3 | 11 => 1,
                15 => 2,
                _ => 0,
            };
            assert_eq!(decide(3, 0, flags, 0, 0), expected);
        }
        assert_eq!(decide(0, -1, 0, 0, 0), INVALID);
        assert_eq!(decide(4, 0, 0, 0, 0), INVALID);
        assert_eq!(decide(3, 0, 16, 0, 0), INVALID);
    }

    fn call(operation: u32, value: &str, count: i32, flags: u32) -> u32 {
        let data: Vec<_> = value.encode_utf16().collect();
        unsafe {
            trureturing_coordinates_v1(operation, data.as_ptr(), data.len() as i32, count, flags)
        }
    }

    #[test]
    fn external_materials_take_priority_even_on_missing_or_conflicting_paths() {
        for count in [0, 1, 2] {
            let flags = if count == 1 { EXACT } else { 0 };
            for path in [
                "experiments/x",
                "Evidence/D5/experiments/x",
                "docs/reports/sub/README.md",
                "docs/reports/LICENSE/results.txt",
                "docs/reports/licenses/x.json",
            ] {
                assert_eq!(call(0, path, count, flags), 2);
            }
            for path in [
                "docs/reports/README.md",
                "docs/reports/licenses/sub/x.md",
                "docs/reports/x/third-party-notice.txt",
                "docs/reports/LICENSE-MIT.txt",
            ] {
                assert_eq!(call(0, path, count, flags), if count == 1 { 0 } else { 3 });
            }
        }
    }

    #[test]
    fn exact_entries_preserve_semantic_checks_and_strict_source_requirements() {
        for path in ["Makefile", "agents/build.md"] {
            assert_eq!(call(0, path, 1, 0), 4);
            assert_eq!(call(0, path, 1, EXACT), 0);
        }
        for path in ["Reg/lakefile.toml", "Reg/lake-manifest.json", "src/a"] {
            assert_eq!(call(0, path, 1, EXACT), 0);
            assert_eq!(call(0, path, 1, 0), 1);
        }
        for path in [
            "Reg/D5/Q",
            "D5/Q",
            "Blueprint/Q",
            "Evidence/Q",
            "Library/Q",
            "Papers/Q",
            "Chronicle/Q",
            "Meta/Digestion/Q",
            "Golden/Q",
        ] {
            assert_eq!(call(0, path, 1, EXACT), 1);
        }
        for flags in 0..64 {
            assert_eq!(
                call(0, "strict/X.lean", 1, flags),
                if flags & 62 == 62 { 0 } else { 5 }
            );
            assert_eq!(call(0, "strict/X.txt", 1, flags), 5);
        }
    }

    #[test]
    fn segment_and_scope_wire_values_preserve_domain_and_depth() {
        for (value, safe, camel) in [
            ("A1", 1, 1),
            ("x-y", 1, 0),
            ("..", 0, 0),
            ("A\u{e9}", 0, 0),
            ("A\0B", 0, 0),
        ] {
            assert_eq!(call(1, value, 0, 0), safe);
            assert_eq!(call(2, value, 0, 0), camel);
        }
        for (zone, scope) in [
            ("experiments", 1),
            ("kernels", 2),
            ("X_Certificates", 3),
            ("S1", 0),
        ] {
            assert_eq!(call(3, zone, 2, 0), scope);
            assert_eq!(call(3, zone, 3, 0), 0);
        }
        assert_eq!(call(3, "S1", 3, 1), 4);
        assert_eq!(call(0, "x", 2, EXACT), INVALID);
        assert_eq!(call(0, "x", -1, 0), INVALID);
        assert_eq!(call(3, "x", 3, 2), INVALID);
        assert_eq!(call(4, "x", 0, 0), INVALID);
    }
}
