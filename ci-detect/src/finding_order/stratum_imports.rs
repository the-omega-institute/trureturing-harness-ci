use crate::policy::finding;
use crate::policy::lean_closure::{self, ImportFinding, ImportZone};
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

fn target(module: &[u16]) -> Option<Vec<u16>> {
    if !module.starts_with(&b"D5.".map(u16::from)) {
        return None;
    }
    Some(
        module
            .iter()
            .map(|&c| if c == 46 { 47 } else { c })
            .chain(".lean".encode_utf16())
            .collect(),
    )
}

fn evaluate(paths: &[&[u16]], read: Read, visit: Visit) -> Result<(), ()> {
    let mut files: Vec<_> = paths
        .iter()
        .enumerate()
        .filter(|(_, path)| managed(path))
        .collect();
    files.sort_by(|a, b| finding::ordinal(a.1, b.1).cmp(&0));
    for (index, source) in files {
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
            let (prefix, suffix) =
                match lean_closure::import_finding(present, present && allowed(source, &path)) {
                    ImportFinding::None => continue,
                    ImportFinding::Missing => ("managed import ", " does not exist"),
                    ImportFinding::Forbidden => ("stratum closure may not import ", ""),
                };
            let message: Vec<_> = prefix
                .encode_utf16()
                .chain(path)
                .chain(suffix.encode_utf16())
                .collect();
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
