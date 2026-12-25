use super::*;
use std::ptr::null;

#[test]
fn rejected_messages_discard_partial_rows_and_keep_first_error() {
    let mut sink = Reply::default();
    let row = [0xd800, 0, 0xdc00];
    let error = [0x4e2d];
    unsafe {
        assert_eq!(emit(&mut sink, row.as_ptr(), 3), 0);
        assert_eq!(failure(&mut sink, error.as_ptr(), 1), 0);
        assert_eq!(emit(&mut sink, row.as_ptr(), 3), 2);
        assert_eq!(failure(&mut sink, row.as_ptr(), 3), 2);
    }
    assert_eq!(sink.finish(0).unwrap_err(), "中");
    for len in [-1, 1] {
        let mut sink = Reply::default();
        assert_eq!(unsafe { emit(&mut sink, null(), len) }, 2);
        assert!(sink.finish(0).is_err());
    }
    for code in [1, 2, -1, i32::MAX] {
        assert!(Reply::default().finish(code).is_err());
    }
}

#[test]
fn messages_are_copied_before_return_without_unicode_normalization() {
    let mut sink = Reply::default();
    let mut row = [0xd800, 0, 0xdc00];
    unsafe {
        assert_eq!(emit(&mut sink, row.as_ptr(), 3), 0);
        assert_eq!(emit(&mut sink, null(), 0), 0);
        row.fill(4);
        assert_eq!(emit(&mut sink, row.as_ptr(), 1), 0);
    }
    assert_eq!(
        sink.finish(0).unwrap(),
        [vec![0xd800, 0, 0xdc00], vec![], vec![4]]
    );
}

#[test]
fn missing_application_is_checked_lazily_and_does_not_rebind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    // No load is possible: both locations are in an empty, private directory.
    let syntax = unsafe { ScribeSyntax::new(path, path) };
    assert!(syntax.methods.get().is_none());
    let error = syntax.count("").unwrap_err();
    assert!(error.contains("StrataLint.Scribe.dll"));
    assert!(syntax.methods.get().is_some());
    assert_eq!(syntax.scan("text").unwrap_err(), error);
    assert!(unsafe { host::load(Path::new("relative"), path) }.is_err());
}
