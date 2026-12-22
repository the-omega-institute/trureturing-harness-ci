use crate::policy::judge_inputs::{self, Step};

type Exchange = extern "C" fn(Step, i32) -> i32;

fn materialize(names: &[&[u16]], mut exchange: impl FnMut(Step, i32) -> i32) -> Result<(), ()> {
    for index in super::ordered(names, 0) {
        let path = names[index as usize];
        let mut step = judge_inputs::start(path);
        loop {
            match step {
                Step::Done => break,
                Step::Failed => return Err(()),
                _ => step = judge_inputs::advance(path, step, exchange(step, index)),
            }
        }
    }
    Ok(())
}

/// # Safety
/// The caller pins both tables and each UTF-16 name for this call. The
/// synchronous callback receives only a step and an original input index.
/// It must report exceptions as failure instead of unwinding across the ABI.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_judge_inputs_v1(
    mode: i32,
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    exchange: Option<Exchange>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: the pinned views do not escape this invocation.
        let names = unsafe { super::paths(names, lengths, count) }?;
        match (mode, exchange) {
            (0, None) => Ok(i32::from(judge_inputs::any(&names))),
            (1, Some(visit)) => materialize(&names, |step, index| visit(step, index)).map(|()| 0),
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
    use Step::{Affected, Opaque, Shell, Yaml};
    use std::ptr;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn exact_roots_are_shared_but_only_actions_route_lowercase_yaml() {
        assert!(!judge_inputs::any(&[]));
        for root in [
            ".github/",
            "tools/ci/workflows/",
            "tools/ci/actions/",
            "tools/scripts/workflow/",
        ] {
            for tail in [
                "", ".yml", "x/y.yaml", "y.YML", "y.Yaml", "y.yml/x", "a.yaml\0",
            ] {
                let path = wide(&format!("{root}{tail}"));
                assert!(judge_inputs::any(&[&wide("other"), &path]));
                let expected =
                    if root != "tools/scripts/workflow/" && matches!(tail, ".yml" | "x/y.yaml") {
                        Yaml
                    } else {
                        Shell
                    };
                let mut seen = Vec::new();
                materialize(&[&path], |step, _| {
                    seen.push(step);
                    i32::from(step == Affected)
                })
                .unwrap();
                assert_eq!(seen, [Opaque, Affected, expected]);
            }
        }
        for name in [
            ".github",
            ".GitHub/a.yml",
            "x/.github/a",
            "tools/ci/action/a",
            "tools/ci/workflow/a",
            "tools/scripts/workflows/a",
            "tools/ci/actionsX/a",
        ] {
            let path = wide(name);
            assert!(!judge_inputs::any(&[&path]));
            materialize(&[&path], |_, _| panic!("out of scope")).unwrap();
        }
    }

    #[test]
    fn ordinal_keys_skip_before_text_and_stop_on_each_failed_exchange() {
        let mut high = wide(".github/");
        high.push(0xd800);
        high.extend(wide(".yaml"));
        let rows = [
            wide(".github/\u{e000}"),
            high.clone(),
            wide(".github/a"),
            wide("docs/a"),
            wide(".github/b"),
            high,
        ];
        let names: Vec<_> = rows.iter().map(Vec::as_slice).collect();
        let expected = [
            (Opaque, 2),
            (Opaque, 4),
            (Affected, 4),
            (Opaque, 1),
            (Affected, 1),
            (Yaml, 1),
            (Opaque, 5),
            (Affected, 5),
            (Yaml, 5),
            (Opaque, 0),
            (Affected, 0),
            (Shell, 0),
        ];
        for failure in [-1, 2] {
            for stop in 0..=expected.len() {
                let mut trace = Vec::new();
                let result = materialize(&names, |step, index| {
                    trace.push((step, index));
                    if trace.len() == stop + 1 {
                        return failure;
                    }
                    i32::from((step == Opaque && index == 2) || (step == Affected && index != 4))
                });
                assert_eq!(result.is_ok(), stop == expected.len());
                assert_eq!(trace, &expected[..(stop + 1).min(expected.len())]);
            }
        }
        assert!(materialize(&[&rows[1]], |step, _| i32::from(step != Opaque)).is_err());
    }

    #[test]
    fn ffi_rejects_bad_spans_and_unpaired_modes_and_recovers() {
        extern "C" fn visit(step: Step, _: i32) -> i32 {
            i32::from(step == Affected)
        }
        let name = wide(".github/a");
        let p = name.as_ptr();
        let len = name.len() as i32;
        let call = |mode, data, sizes, count, callback| unsafe {
            trureturing_judge_inputs_v1(mode, data, sizes, count, callback)
        };
        assert_eq!(call(0, ptr::null(), ptr::null(), 0, None), 0);
        assert_eq!(call(1, ptr::null(), ptr::null(), 0, Some(visit)), 0);
        assert_eq!(call(0, &p, &len, -1, None), -1);
        assert_eq!(call(0, ptr::null(), &len, 1, None), -1);
        assert_eq!(call(0, &p, ptr::null(), 1, None), -1);
        assert_eq!(call(0, &ptr::null(), &len, 1, None), -1);
        assert_eq!(call(0, &p, &-1, 1, None), -1);
        assert_eq!(call(1, &p, &len, 1, None), -1);
        assert_eq!(call(0, &p, &len, 1, Some(visit)), -1);
        assert_eq!(call(2, &p, &len, 1, Some(visit)), -1);
        assert_eq!(call(0, &p, &len, 1, None), 1);
        assert_eq!(call(1, &p, &len, 1, Some(visit)), 0);
    }
}
