use super::*;
use std::ptr::null;

#[test]
fn missing_empty_and_indexed_inputs_stay_distinct() {
    let missing = Bytes::optional(None);
    let empty = Bytes::optional(Some(&[]));
    let indexed = Bytes::new(b"100644");
    assert_eq!([missing.length, empty.length, indexed.length], [-1, 0, 6]);
    assert!(missing.data.is_null());
    assert_eq!(size_of::<Request>(), 10 * size_of::<usize>());
    assert_eq!(size_of::<Pair>(), 4 * size_of::<usize>());
}

#[test]
fn definition_without_roots_is_retained_and_misordered_roots_are_rejected() {
    let mut selection = Selection::default();
    let a = [65u16];
    let b = [66u16];
    let root = [0x4e2d];
    unsafe {
        assert_eq!(definition(&mut selection, a.as_ptr(), 1, null(), -1), 0);
        assert_eq!(definition(&mut selection, b.as_ptr(), 1, null(), -1), 0);
        assert_eq!(
            definition(&mut selection, b.as_ptr(), 1, root.as_ptr(), 1),
            0
        );
        assert_eq!(
            definition(&mut selection, a.as_ptr(), 1, root.as_ptr(), 1),
            2
        );
    }
    assert!(selection.definitions["A"].is_empty());
    assert_eq!(selection.definitions["B"], ["中"]);
    assert!(selection.reply.finish(0).is_err());
}

#[test]
fn a_repository_failure_precedes_any_host_binding() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let args = ["check-current", "--changed-paths-from", "missing"].map(std::ffi::OsString::from);
    let options = crate::source_entry::scoped::parse(&args).unwrap();
    let session = Session {
        root,
        syntax: unsafe { ScribeSyntax::installed(root, root) },
        selected: OnceCell::new(),
    };
    let result = options.check_with_scribe(root, root, None, &session);
    assert_eq!(result.exit, 2);
    assert!(!result.stderr.is_empty());
    assert!(session.syntax.methods.get().is_none());
    assert!(session.selected.get().is_none());
}

#[test]
fn only_a_complete_verification_error_can_reject_content() {
    use crate::policy::dispatch::{scribe_rejected, syntax_complete};
    for code in [-1, 0, 1, 2, 3, 255] {
        for error in [false, true] {
            for invalid in [false, true] {
                assert_eq!(
                    scribe_rejected(code, error, invalid),
                    (code, error, invalid) == (1, true, false)
                );
                assert!(
                    !(syntax_complete(code, error, invalid)
                        && scribe_rejected(code, error, invalid))
                );
            }
        }
    }
}

#[test]
fn a_failed_release_is_not_retried_on_drop() {
    unsafe extern "C" fn release(handle: Handle) -> i32 {
        // SAFETY: the test keeps its counter alive through Drop.
        let calls = unsafe { &*handle.cast::<Cell<i32>>() };
        calls.set(calls.get() + 1);
        2
    }
    for explicit in [false, true] {
        let calls = Cell::new(0);
        let owner = Owner {
            handle: Cell::new(std::ptr::from_ref(&calls).cast_mut().cast()),
            release,
        };
        if explicit {
            assert_eq!(owner.close(), 2);
            assert_eq!(owner.close(), 0);
        }
        drop(owner);
        assert_eq!(calls.get(), 1);
    }
}
