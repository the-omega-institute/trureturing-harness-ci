use super::{camel, describe, parse};
use crate::policy::{self, semantic};

fn fixed(path: &str) -> bool {
    matches!(
        path,
        "Meta/domains.yaml"
            | "Meta/BACKFILL.yaml"
            | "Library/queries.yaml"
            | "D5/X_Assumptions/REGISTRY.md"
            | "D5/X_Frontier/HeartsAuthorizations.md"
            | "Golden/gate-authority-roots.toml"
            | ".github/actions/lean-cache-produce/action.yml"
            | ".github/workflows/lean-cache-publish.yml"
            | ".github/workflows/truth-release-publish.yml"
            | ".github/workflows/ci-publication-verify.yml"
            | ".github/workflows/lean-analysis-fixtures.yml"
            | ".github/CODEOWNERS"
    ) || [
        "src/",
        "tools/",
        "skills/",
        ".codex/skills/",
        "docs/reports/",
        "docs/develop/theory/",
        "Meta/Digestion/backfill/",
        "docs/develop/spec/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || (path.starts_with("docs/develop/archive/theory/") && path.ends_with(".md"))
}

// CLR '$' also matches before a single final LF. Exact suffixes and
// the FILEMAP fragment's '\z' must use the original string.
fn before_lf(path: &str) -> &str {
    path.strip_suffix('\n').unwrap_or(path)
}

fn structured(path: &str) -> bool {
    if crate::git_projection::document(path) || crate::capacity_facts::problem_dossier(path) {
        return true;
    }
    if let Some(module) = path
        .strip_prefix("Golden/Frozen/state/")
        .and_then(|s| s.strip_suffix(".lean.json"))
    {
        return module.split('/').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
    }
    opaque_atom(path)
}

fn opaque_atom(path: &str) -> bool {
    before_lf(path)
        .strip_prefix("Meta/Digestion/atoms/sha256/")
        .is_some_and(|hash| policy::release_hex(hash.as_bytes(), true))
}

fn historical(path: &str) -> u32 {
    semantic::historical(
        path.starts_with("docs/develop/theory/"),
        path == "Meta/BACKFILL.yaml" || path.starts_with("Meta/Digestion/backfill/"),
        path.starts_with("Meta/Digestion/atoms/"),
        opaque_atom(path),
    )
}

/// # Safety
/// The caller supplies a pinned UTF-16 string with len readable units.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_historical_path_v1(data: *const u16, len: i32) -> u32 {
    if data.is_null() || !data.is_aligned() || len < 0 {
        return u32::MAX;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| historical(&String::from_utf16_lossy(units))).unwrap_or(u32::MAX)
}

fn future(path: &str) -> Option<(bool, bool)> {
    let (prefix, rest) = match path.split_once('/')? {
        ("Blueprint", rest) => ("Blueprint/", rest),
        ("Evidence", rest) => ("Evidence/", rest),
        _ => ("", path),
    };
    let (number, tail) = rest.strip_prefix('D')?.split_once('/')?;
    if !semantic::future_number(number.as_bytes()) {
        return None;
    }
    let candidate = format!("{prefix}D5/{tail}");
    if !policy::repository_path(&candidate.encode_utf16().collect::<Vec<_>>()) {
        return None;
    }
    let gid = describe(&candidate)?.gid?;
    let address = parse(&gid)?;
    let coords = address.coordinates.join("/");
    let printed = match address.plane {
        "F" if address.selector.is_none() => format!("D5/{coords}"),
        "B" => format!("D5/B/{coords}"),
        "E" => format!("D5/E/{coords}.{}--{}", address.selector?, address.tag?),
        _ => return None,
    };
    Some((printed == gid, address.path == candidate))
}

fn exempt(path: &str) -> bool {
    let projection = path
        .strip_prefix("Golden/Projection/")
        .and_then(|s| s.strip_suffix(".json"))
        .is_some_and(|stem| {
            !stem.is_empty()
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        });
    let workflow = before_lf(path)
        .strip_prefix(".github/workflows/ci-")
        .and_then(|s| s.strip_suffix(".yml"))
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    let round_trip = future(path);
    let (printed, same_path) = round_trip.unwrap_or_default();
    semantic::exempt(
        fixed(path),
        structured(path),
        projection,
        round_trip.is_some(),
        printed,
        same_path,
        workflow,
    )
}

fn decision(path: &str, operation: u32) -> u32 {
    let family = path.split('/').next().unwrap_or_default();
    match operation {
        0 => u32::from(exempt(path)),
        1 => {
            let leaf = path.rsplit('/').next().unwrap_or_default();
            let module = leaf.split('.').next().unwrap_or_default();
            semantic::inferred(
                family == "D5",
                family == "Evidence",
                family == "Blueprint",
                camel(before_lf(module)),
            )
        }
        2 => semantic::unknown(family == ".github", family == "Meta", family == "tools"),
        _ => u32::MAX,
    }
}

/// # Safety
/// The caller supplies a pinned UTF-16 string with len readable units.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_semantic_path_v1(
    operation: u32,
    data: *const u16,
    len: i32,
) -> u32 {
    if data.is_null() || !data.is_aligned() || len < 0 {
        return u32::MAX;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| decision(&String::from_utf16_lossy(units), operation))
        .unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(op: u32, path: &str) -> u32 {
        let units: Vec<_> = path.encode_utf16().collect();
        unsafe { trureturing_semantic_path_v1(op, units.as_ptr(), units.len() as i32) }
    }

    #[test]
    fn future_coordinates_are_lexical_and_require_exact_round_trips() {
        for theory in ["0", "05", "6", &"9".repeat(1024)] {
            for (prefix, tail) in [
                ("", "S0/Unknown/Proof.lean"),
                ("Blueprint/", "S0/Unknown/Proof.md"),
                ("Evidence/", "S0/Unknown/Proof.field.json"),
                ("Evidence/", "kernels/Kernel.field.json"),
            ] {
                assert_eq!(call(0, &format!("{prefix}D{theory}/{tail}")), 1);
            }
        }
        for path in [
            "D5/S0/Unknown/Proof.lean",
            "D６/S0/Unknown/Proof.lean",
            "D6/S0/Unknown/Proof.name.lean",
            "D6/S0/Unknown/Unknown/Proof.lean",
            "Blueprint/D6/S0/Unknown/Proof.scribe.cs",
            "Evidence/D6/S0/Unknown/Proof.json",
            "Evidence/D6/S0/Unknown/Proof.field.JSON",
            "D6/S0/Unknown/Proof.lean\n",
        ] {
            assert_eq!(call(0, path), 0, "{path}");
        }
    }

    #[test]
    fn history_distinguishes_projection_from_opaque_contents() {
        for (value, kind) in [
            ("docs/develop/theory/m", 3),
            ("docs/develop/theory", 0),
            ("Meta/Digestion/atoms/raw", 1),
            ("Meta/Digestion/backfill/a", 1),
            ("Meta/BACKFILL.yaml", 1),
            ("Meta/BACKFILL.yaml\n", 0),
        ] {
            let units: Vec<_> = value.encode_utf16().collect();
            assert_eq!(
                unsafe { trureturing_historical_path_v1(units.as_ptr(), units.len() as i32) },
                kind
            );
        }
        let hash = format!("Meta/Digestion/atoms/sha256/{}", "f".repeat(64));
        for (suffix, kind) in [("", 2), ("\n", 2), ("\n\n", 1), ("\r\n", 1), ("0", 1)] {
            let path = format!("{hash}{suffix}");
            assert_eq!(historical(&path), kind);
            assert_eq!(structured(&path), kind == 2);
        }
        assert_eq!(
            unsafe { trureturing_historical_path_v1(std::ptr::null(), 0) },
            u32::MAX
        );
        assert_eq!(unsafe { trureturing_historical_path_v1(&0, -1) }, u32::MAX);
    }

    #[test]
    fn structured_paths_preserve_end_anchors_and_stem_alphabets() {
        for path in [
            "Meta/FILEMAP.ab.foo9.toml",
            "Problems/a-b2.md\n",
            ".github/workflows/ci-1-x.yml\n",
            "Golden/Projection/a-_3.json",
            "Golden/Frozen/state/A_B/D5/Ring.lean.json",
            "docs/develop/archive/theory/a.md",
            &format!("Meta/Digestion/atoms/sha256/{}\n", "f".repeat(64)),
        ] {
            assert_eq!(call(0, path), 1, "{path}");
        }
        for path in [
            "Meta/FILEMAP.9.toml",
            "Meta/FILEMAP.a.toml\n",
            "Problems/a--b.md",
            "Golden/Projection/a.json\n",
            "Golden/Projection/a.b.json",
            "Golden/Projection/.json",
            "Golden/Frozen/state/abc/A.lean.json",
            ".github/workflows/ci-A.yml",
            ".github/workflows/ci-a.yml\r\n",
            &format!("Meta/Digestion/atoms/sha256/{}", "F".repeat(64)),
        ] {
            assert_eq!(call(0, path), 0, "{path}");
        }
    }

    #[test]
    fn reasons_and_invalid_calls_are_disjoint() {
        for (input, reason) in [
            ("D5/bad.lean", 1),
            ("Evidence/D5/bad.f.json", 1),
            ("D5/A\n.name.lean", 2),
            ("Blueprint/D5/bad.md", 2),
            ("Evidence/D5/A.bad.json", 3),
            ("Library/bad.md", 3),
        ] {
            assert_eq!(call(1, input), reason);
        }
        for (input, reason) in [(".github/x", 4), ("Meta/x", 5), ("tools", 6), ("meta/x", 7)] {
            assert_eq!(call(2, input), reason);
        }
        assert_eq!(call(3, ""), u32::MAX);
        assert_eq!(
            unsafe { trureturing_semantic_path_v1(0, std::ptr::null(), 0) },
            u32::MAX
        );
        assert_eq!(unsafe { trureturing_semantic_path_v1(0, &0, -1) }, u32::MAX);
    }
}
