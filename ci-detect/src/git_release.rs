//! Policy for the installed reader. The caller owns streams and compares raw bytes.
use crate::policy;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// The original Git order is observable in the pre-substitution Inspector manifest.
pub(crate) type Changes = indexmap::IndexMap<String, u8>;

// A copy source is provenance. Its destination is a separate addition.
pub(crate) fn changed_paths(changes: &Changes) -> impl Iterator<Item = &String> {
    changes
        .iter()
        .filter(|(_, kind)| policy::manifest_change(**kind))
        .map(|(path, _)| path)
}

pub(crate) fn tool(path: &str) -> bool {
    path.starts_with("tools/")
}

pub(crate) fn valid(path: &str) -> bool {
    policy::repository_path(&path.encode_utf16().collect::<Vec<_>>())
}

pub(crate) fn inventory(paths: &[String]) -> bool {
    let mut unique = HashSet::new();
    !paths.is_empty()
        && paths
            .iter()
            .all(|path| tool(path) && valid(path) && unique.insert(path))
}

pub(crate) fn replace(changes: &mut Changes, replacement: impl IntoIterator<Item = (String, u8)>) {
    changes.retain(|path, _| !tool(path));
    changes.extend(replacement);
}

pub(crate) fn retire(changes: &mut Changes, paths: impl IntoIterator<Item = String>) {
    replace(changes, paths.into_iter().map(|path| (path, 2)));
}

pub(crate) fn status(data: &[u8]) -> Result<Changes, i32> {
    let text = std::str::from_utf8(data).map_err(|_| -2)?;
    let mut fields = text.split('\0').filter(|s| !s.is_empty());
    let mut changes = Changes::new();
    let mut add = |path: &str, kind: u8| {
        changes
            .entry(path.to_owned())
            .and_modify(|old| *old = policy::git_preferred_change(*old, kind))
            .or_insert(kind);
    };
    while let Some(token) = fields.next() {
        let path = fields.next().ok_or(-5)?;
        match token.as_bytes() {
            b"A" => add(path, 0),
            b"D" => add(path, 2),
            b"M" | b"T" | b"U" | b"X" | b"B" => add(path, 1),
            [op @ (b'C' | b'R'), score @ ..]
                if !score.is_empty() && score.iter().all(u8::is_ascii_digit) =>
            {
                add(path, if *op == b'C' { 3 } else { 2 });
                add(fields.next().ok_or(-5)?, 0);
            }
            _ => return Err(-5),
        }
    }
    Ok(changes)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    ProtectedCommit {
        base: String,
        resolved: String,
    },
    ComparisonProbe {
        exit: i32,
    },
    Hex {
        text: Option<String>,
        digest: bool,
    },
    Archive {
        expected: String,
        actual: String,
    },
    Member {
        path: String,
        regular: bool,
        executable: bool,
    },
    Installed {
        regular: bool,
        mode: bool,
        bytes: Option<bool>,
        hash: Option<bool>,
    },
    Source {
        pin: bool,
        tools: bool,
    },
    Change {
        before: bool,
        after: bool,
        mode: bool,
        body: bool,
    },
    Untracked {
        changes: Changes,
        paths: Vec<String>,
    },
    Replace {
        changes: Changes,
        release: Option<Changes>,
        retired: Option<Vec<String>>,
    },
    Inventory {
        paths: Vec<String>,
    },
    Retirement {
        available: bool,
        absent: bool,
        active: bool,
        registration: bool,
    },
}

fn encode(value: impl Serialize) -> Result<Vec<u8>, i32> {
    serde_json::to_vec(&value).map_err(|_| -1)
}

pub(super) fn run(operation: i32, data: &[u8]) -> Result<Vec<u8>, i32> {
    if operation == 8 {
        return encode(status(data)?);
    }
    use Request::*;
    match serde_json::from_slice(data).map_err(|_| -1)? {
        ProtectedCommit { base, resolved } => encode(
            policy::release_hex(base.as_bytes(), false)
                && policy::protected_commit(base.as_bytes(), resolved.as_bytes()),
        ),
        ComparisonProbe { exit } => encode(policy::comparison_probe(exit)),
        Hex { text, digest } => {
            encode(text.is_some_and(|s| policy::release_hex(s.as_bytes(), digest)))
        }
        Archive { expected, actual } => {
            encode(policy::release_hex(expected.as_bytes(), true) && expected == actual)
        }
        Member {
            path,
            regular,
            executable,
        } => encode(policy::release_member(
            regular,
            tool(&path),
            valid(&path),
            executable,
        )),
        Installed {
            regular,
            mode,
            bytes,
            hash,
        } => encode(policy::release_matches(regular, mode, bytes, hash)),
        Source { pin, tools } => encode(policy::release_source(pin, tools)),
        Change {
            before,
            after,
            mode,
            body,
        } => encode(policy::release_change(before, after, mode, body)),
        Untracked { mut changes, paths } => {
            let mut retained = vec![];
            for path in paths {
                let (kind, keep) = policy::git_untracked(changes.get(&path).copied());
                if keep {
                    retained.push(path.clone());
                }
                changes.insert(path, kind);
            }
            encode(serde_json::json!({"Changes":changes, "Retained":retained}))
        }
        Replace {
            mut changes,
            release,
            retired,
        } => {
            match (release, retired) {
                (Some(released), None) => replace(&mut changes, released),
                (None, Some(paths)) => retire(&mut changes, paths),
                _ => return Err(-1),
            }
            encode(changes)
        }
        Inventory { paths } => encode(inventory(&paths)),
        Retirement {
            available,
            absent,
            active,
            registration,
        } => encode(policy::retired_eligible(
            available,
            absent,
            active,
            registration,
        )),
    }
}

#[test]
fn protected_comparisons_preserve_case_and_probe_failures() {
    let compare = |base: &str, resolved: &str| {
        let request = serde_json::json!({"op":"protected_commit","base":base,"resolved":resolved});
        serde_json::from_slice::<bool>(&run(9, &serde_json::to_vec(&request).unwrap()).unwrap())
            .unwrap()
    };
    let base = "ABcd012345".repeat(4);
    assert!(compare(&base, &base.to_ascii_lowercase()));
    assert!(!compare(&base, &"a".repeat(40)));
    assert!(!compare(&base, &base[..39]));
    assert!(!compare(&"g".repeat(40), &"g".repeat(40)));
    for (exit, expected) in [(0, 0), (1, 1), (-1, 2), (2, 2), (128, 2), (i32::MAX, 2)] {
        let request = serde_json::json!({"op":"comparison_probe","exit":exit});
        let result = run(9, &serde_json::to_vec(&request).unwrap()).unwrap();
        assert_eq!(serde_json::from_slice::<i32>(&result).unwrap(), expected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn request(input: Value) -> Value {
        serde_json::from_slice(&run(9, &serde_json::to_vec(&input).unwrap()).unwrap()).unwrap()
    }

    #[test]
    fn score_and_priority_preserve_real_changes() {
        assert_eq!(
            run(8, b"M\0z\0D\0b\0A\0a\0A\0z").unwrap(),
            br#"{"z":0,"b":2,"a":0}"#
        );
        let changes = status(b"C100\0a\0b\0M\0a\0R85\0b\0c\0T\0c\0D\0same\0A\0same").unwrap();
        assert_eq!(json!(changes), json!({"a":1,"b":2,"c":0,"same":2}));
        for invalid in [
            b"R1\0a\0".as_slice(),
            b"C\0a\0b",
            b"R-1\0a\0b",
            b"D",
            b"Z\0a",
        ] {
            assert_eq!(status(invalid), Err(-5));
        }
        assert_eq!(status(b"M\0\xff"), Err(-2));
        let order = [2, 0, 1, 3];
        for (i, &a) in order.iter().enumerate() {
            for (j, &b) in order.iter().enumerate() {
                assert_eq!(policy::git_preferred_change(a, b), order[i.min(j)]);
            }
        }
    }

    #[test]
    fn retained_files_and_release_replacement_are_separate() {
        let changes = json!({"tools/real":2,"Meta/tools-release.json":2,"x":1});
        let merged =
            request(json!({"op":"untracked","changes":changes,"paths":["tools/real","x","y"]}));
        assert_eq!(merged["Retained"], json!(["tools/real"]));
        assert_eq!(merged["Changes"]["x"], 1);
        assert_eq!(merged["Changes"]["y"], 0);
        for (release, retired, kind) in [
            (json!({"tools/member":1}), Value::Null, 1),
            (Value::Null, json!(["tools/member"]), 2),
        ] {
            let result = request(
                json!({"op":"replace","changes":changes,"release":release,"retired":retired}),
            );
            assert_eq!(
                result,
                json!({"Meta/tools-release.json":2,"x":1,"tools/member":kind})
            );
        }
    }

    #[test]
    fn verify_digest_and_modes_and_reject_bad_paths() {
        for (text, digest, valid) in [
            ("a".repeat(64), true, true),
            ("F".repeat(64), true, false),
            ("B".repeat(40), false, true),
            ("a".repeat(39), false, false),
            ("g".repeat(64), true, false),
        ] {
            assert_eq!(
                request(json!({"op":"hex","text":text,"digest":digest})),
                valid
            );
        }
        for (path, regular, executable, mode) in [
            ("tools/f", true, true, 2),
            ("tools/f", true, false, 1),
            ("tools/../x", true, true, 0),
            ("tools/x", false, false, 0),
            ("tool/x", true, true, 0),
        ] {
            assert_eq!(
                request(
                    json!({"op":"member","path":path,"regular":regular,"executable":executable})
                ),
                mode
            );
        }
        for paths in [
            json!([]),
            json!(["tools/a", "tools/a"]),
            json!(["tools/../a"]),
            json!(["other"]),
        ] {
            assert_eq!(request(json!({"op":"inventory","paths":paths})), false);
        }
    }

    #[test]
    fn release_changes_and_retirement_require_exact_inputs() {
        for mask in 0..16 {
            let a = mask & 1 != 0;
            let b = mask & 2 != 0;
            let c = mask & 4 != 0;
            let d = mask & 8 != 0;
            assert_eq!(policy::retired_eligible(a, b, c, d), mask == 11);
            assert_eq!(policy::release_matches(a, b, Some(c), Some(d)), mask == 15);
            assert_eq!(
                policy::release_change(a, b, c, d),
                match (a, b) {
                    (false, true) => Some(0),
                    (true, false) => Some(2),
                    (true, true) if !c || !d => Some(1),
                    _ => None,
                }
            );
        }
        assert!(policy::release_matches(true, true, None, None));
    }
}
