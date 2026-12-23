use crate::policy::finding;
use crate::policy::generality::import_path as target;
use crate::policy::lean_closure::{self, ImportFinding, ImportZone};
use crate::source_entry::scoped::Finding;
use indexmap::IndexMap;
use std::{ptr, slice};

type Read = extern "C" fn(i32, i32, *mut *const u16) -> i32;
type Visit = extern "C" fn(Operation, i32, *const u16, i32) -> i32;

#[derive(Clone, Copy)]
#[repr(i32)]
enum Operation {
    Present,
    Emit,
}

fn managed(path: &[u16]) -> bool {
    // Reg modules belong to the report but not to this scope.
    lean_closure::report_member(
        path == b"Trureturing.lean".map(u16::from),
        path.starts_with(&b"D5/".map(u16::from)),
        false,
        path.ends_with(&b".lean".map(u16::from)),
    )
}

fn zone(path: &[u16]) -> ImportZone {
    let mut parts = path.split(|unit| *unit == u16::from(b'/'));
    let Some(name) = parts.nth(1) else {
        return ImportZone::Short;
    };
    if parts.next().is_none() {
        return ImportZone::Short;
    }
    match name {
        [83, digit @ 48..=52] => ImportZone::Stratum(*digit),
        _ if name == b"X_Frontier".map(u16::from) => ImportZone::Frontier,
        _ if name == b"X_Assumptions".map(u16::from) => ImportZone::Assumptions,
        _ if name == b"X_Certificates".map(u16::from) => ImportZone::Certificates,
        _ => ImportZone::Other,
    }
}

fn allowed(source: &[u16], target: &[u16]) -> bool {
    let root = source == b"Trureturing.lean".map(u16::from);
    let frontier = b"/X_Frontier/".map(u16::from);
    lean_closure::import_allowed(
        root,
        root && target.windows(frontier.len()).any(|part| part == frontier),
        zone(source),
        zone(target),
    )
}

fn sources<T, P: AsRef<[u16]>>(paths: impl Iterator<Item = (T, P)>) -> Vec<(T, P)> {
    let mut files: Vec<_> = paths.filter(|(_, path)| managed(path.as_ref())).collect();
    files.sort_by(|a, b| finding::ordinal(a.1.as_ref(), b.1.as_ref()).cmp(&0));
    files
}

fn message(source: &[u16], path: Vec<u16>, present: bool) -> Option<Vec<u16>> {
    let (prefix, suffix) =
        match lean_closure::import_finding(present, present && allowed(source, &path)) {
            ImportFinding::None => return None,
            ImportFinding::Missing => ("managed import ", " does not exist"),
            ImportFinding::Forbidden => ("stratum closure may not import ", ""),
        };
    Some(
        prefix
            .encode_utf16()
            .chain(path)
            .chain(suffix.encode_utf16())
            .collect(),
    )
}

pub(crate) fn scoped<M>(
    files: &IndexMap<String, M>,
    imports: impl Fn(&M) -> &[String],
    mut present: impl FnMut(&str) -> bool,
) -> Result<Vec<Finding>, String> {
    let paths = files
        .iter()
        .map(|(p, file)| (file, p.encode_utf16().collect::<Vec<_>>()));
    let mut findings = Vec::new();
    for (file, source) in sources(paths) {
        for name in imports(file) {
            let Some(path) = target(&name.encode_utf16().collect::<Vec<_>>()) else {
                continue;
            };
            // RepositorySnapshot.TryGetFile checks path syntax before looking up a key.
            let exists = crate::policy::repository_path(&path)
                && present(&String::from_utf16(&path).map_err(|_| "invalid native import result")?);
            if let Some(text) = message(&source, path, exists) {
                findings.push(Finding {
                    path: Some(source.clone()),
                    message: Some(text),
                    effect: None,
                });
            }
        }
    }
    Ok(findings)
}

fn evaluate(paths: &[&[u16]], read: Read, visit: Visit) -> Result<(), ()> {
    for (index, source) in sources(paths.iter().copied().enumerate()) {
        let file = index as i32;
        let mut pointer = ptr::null();
        let rows = read(file, -1, &mut pointer);
        if rows < 0 {
            return Err(());
        }
        for row in 0..rows {
            pointer = ptr::null();
            let length = usize::try_from(read(file, row, &mut pointer)).map_err(|_| ())?;
            if length == 0 {
                continue;
            }
            if !super::valid_span(pointer, length) {
                return Err(());
            }
            // SAFETY: read pins this import until the next callback. The
            // derived target owns its buffer before snapshot lookup starts.
            let module = unsafe { slice::from_raw_parts(pointer, length) };
            let Some(path) = target(module) else { continue };
            let len = i32::try_from(path.len()).map_err(|_| ())?;
            let present = match visit(Operation::Present, file, path.as_ptr(), len) {
                0 => false,
                1 => true,
                _ => return Err(()),
            };
            let Some(message) = message(source, path, present) else {
                continue;
            };
            let len = i32::try_from(message.len()).map_err(|_| ())?;
            if visit(Operation::Emit, file, message.as_ptr(), len) != 0 {
                return Err(());
            }
        }
    }
    Ok(())
}

/// # Safety
/// The caller pins both tables and the path buffers until return. Read
/// supplies one pinned module until the next callback. Visits are synchronous,
/// cannot unwind, and must not retain the given path or message.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_stratum_imports_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    read: Option<Read>,
    visit: Option<Visit>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: all paths remain pinned for the entire evaluation.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        match (read, visit) {
            (None, None) if count == 1 => Ok(i32::from(managed(paths[0]))),
            (Some(read), Some(visit)) => evaluate(&paths, read, visit).map(|()| 0),
            _ => Err(()),
        }
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn scope_and_target_do_not_normalize_modules() {
        for name in ["Reg/A.lean", "Reg.lean", "D5/A.Lean", "Trureturing.lean.md"] {
            assert!(!managed(&wide(name)));
        }
        for name in ["D5/A.lean", "Trureturing.lean", "D5/.lean"] {
            assert!(managed(&wide(name)));
        }
        assert_eq!(target(&wide("D5..A.")), Some(wide("D5//A/.lean")));
        assert_eq!(target(&wide("d5.X")), None);
        assert_eq!(target(&wide("D5")), None);
        let mut module = wide("D5.");
        module.push(0xd800);
        let mut path = wide("D5/");
        path.push(0xd800);
        path.extend(wide(".lean"));
        assert_eq!(target(&module), Some(path));
    }

    #[test]
    fn root_frontier_and_short_path_precedence() {
        let ok = |source: &str, target: &str| allowed(&wide(source), &wide(target));
        assert!(ok("Trureturing.lean", "D5/A.lean"));
        assert!(!ok("Trureturing.lean", "D5/S0/X_Frontier/A.lean"));
        assert!(ok("D5/S2/A.lean", "D5/S0/X_Frontier/A.lean"));
        assert!(!ok("D5/X_Frontier/A.lean", "D5/A.lean"));
        assert!(ok("D5/X_Frontier/A.lean", "D5/X_Frontier/B.lean"));
        assert!(ok("D5/X_Certificates/A.lean", "D5/X_Assumptions/B.lean"));
        assert!(!ok("D5/X_Assumptions/A.lean", "D5/X_Assumptions/B.lean"));
        for a in 0..5 {
            for b in 0..5 {
                assert_eq!(
                    ok(&format!("D5/S{a}/A.lean"), &format!("D5/S{b}/B.lean")),
                    b <= a
                );
            }
        }
    }

    #[test]
    fn scoped_uses_snapshot_membership_and_keeps_import_order_and_duplicates() {
        let files = IndexMap::from([
            ("Trureturing.lean".into(), vec!["D5.S0.X_Frontier.X".into()]),
            ("Reg/M.lean".into(), vec!["Reg".into()]),
            (
                "D5/S0/A.lean".into(),
                vec![
                    "D5.S4.Z".into(),
                    "D5.No".into(),
                    "D5.No".into(),
                    "D5..Bad".into(),
                    "d5.Ignore".into(),
                    "Reg.Extra".into(),
                ],
            ),
        ]);
        let mut lookups = Vec::new();
        let rows = scoped(
            &files,
            |names| {
                assert_ne!(names[0], "Reg");
                names
            },
            |path| {
                lookups.push(path.to_owned());
                path != "D5/No.lean"
            },
        )
        .unwrap();
        assert_eq!(
            lookups,
            [
                "D5/S4/Z.lean",
                "D5/No.lean",
                "D5/No.lean",
                "D5/S0/X_Frontier/X.lean"
            ]
        );
        let expected = [
            (
                "D5/S0/A.lean",
                "stratum closure may not import D5/S4/Z.lean",
            ),
            ("D5/S0/A.lean", "managed import D5/No.lean does not exist"),
            ("D5/S0/A.lean", "managed import D5/No.lean does not exist"),
            ("D5/S0/A.lean", "managed import D5//Bad.lean does not exist"),
            (
                "Trureturing.lean",
                "stratum closure may not import D5/S0/X_Frontier/X.lean",
            ),
        ];
        assert_eq!(rows.len(), expected.len());
        for (row, (path, text)) in rows.iter().zip(expected) {
            assert_eq!(row.path, Some(wide(path)));
            assert_eq!(row.message, Some(wide(text)));
            assert_eq!(row.effect, None);
        }
    }

    #[test]
    fn scoped_sorts_sources_by_utf16_before_reading_their_imports() {
        let files = IndexMap::from([
            ("D5/S1/\u{e000}.lean".into(), vec!["D5.B".into()]),
            ("D5/S1/\u{10000}.lean".into(), vec!["D5.A".into()]),
        ]);
        let mut seen = Vec::new();
        scoped(
            &files,
            |names| names,
            |p| {
                seen.push(p.to_owned());
                false
            },
        )
        .unwrap();
        assert_eq!(seen, ["D5/A.lean", "D5/B.lean"]);
    }

    #[test]
    fn failure_stops_at_the_first_managed_source_in_ordinal_order() {
        use std::sync::atomic::{AtomicI32, Ordering};
        static FIRST: AtomicI32 = AtomicI32::new(-1);
        extern "C" fn stop(file: i32, _: i32, _: *mut *const u16) -> i32 {
            FIRST.store(file, Ordering::Relaxed);
            -1
        }
        extern "C" fn empty(_: i32, _: i32, _: *mut *const u16) -> i32 {
            0
        }
        extern "C" fn reject(_: Operation, _: i32, _: *const u16, _: i32) -> i32 {
            -1
        }
        let files: &[&[u16]] = &[&wide("D5/Z.lean"), &wide("D5/A.lean"), &wide("D5/0.md")];
        assert_eq!(evaluate(files, stop, reject), Err(()));
        assert_eq!(FIRST.load(Ordering::Relaxed), 1);
        assert_eq!(evaluate(files, empty, reject), Ok(()));
    }
}
