use crate::policy::judge_inputs::{
    self, CommandQuery, CommandReader, CommandWord, Dispatch, Step, YamlState, YamlStep,
};

type Exchange = extern "C" fn(Step, i32) -> i32;

type YamlExchange = extern "C" fn(YamlStep, i32, *mut *const u16) -> i32;

type CommandExchange = extern "C" fn(CommandQuery, i32, i32, *mut *const u16) -> i32;

// Constructed only for the duration of trureturing_judge_command_v1.
struct Words(CommandExchange);

impl CommandReader for Words {
    fn word(&self, index: i32) -> Option<CommandWord> {
        let mut data = std::ptr::null();
        let len = usize::try_from((self.0)(CommandQuery::Word, index, 0, &mut data)).ok()?;
        if !super::valid_span(data, len) {
            return None;
        }
        // SAFETY: finish reading before another callback can release the pin.
        let word = unsafe { std::slice::from_raw_parts(data, len) };
        Some(judge_inputs::command_word(word))
    }

    fn lookup(&self, query: CommandQuery, index: i32, len: usize) -> i32 {
        let Ok(len) = i32::try_from(len) else {
            return -1;
        };
        let mut unused = std::ptr::null();
        (self.0)(query, index, len, &mut unused)
    }
}

/// # Safety
/// The callback supplies a pinned UTF-16 word until the next call and
/// answers ordinal lookups over its requested prefix. Exceptions return
/// failure. The caller provides one disjoint writable index.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_judge_command_v1(
    count: i32,
    exchange: Option<CommandExchange>,
    selected: *mut i32,
) -> i32 {
    let Some(exchange) = exchange else {
        return -1;
    };
    if count < 0 || !super::valid_span(selected, 1) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let (action, index) = judge_inputs::judge_command(&Words(exchange), count);
        if action == Dispatch::Failed {
            return -1;
        }
        // SAFETY: one validated output slot, after all callbacks have returned.
        unsafe { selected.write(index) };
        action as i32
    })
    .unwrap_or(-1)
}

pub(crate) fn walk_yaml(limit: usize, mut ask: impl FnMut(YamlStep, i32) -> i32) -> i32 {
    let mut stack = Vec::new();
    let mut state = YamlState {
        step: YamlStep::Root,
        uses: false,
        command: false,
        offset: 0,
    };
    loop {
        match state.step {
            YamlStep::Done if stack.is_empty() => return 0,
            YamlStep::Done | YamlStep::Failed | YamlStep::Leave => return -1,
            step => {
                let reply = ask(step, state.offset);
                state = judge_inputs::yaml_tick(state, reply, &mut stack, limit);
            }
        }
    }
}

/// # Safety
/// The CLR owns the document graph and enumerators. A returned key is a
/// pinned UTF-16 span valid up to the next callback. Null with length zero
/// ends a mapping, distinct from an empty key or a non-scalar key.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_judge_yaml_v1(limit: i32, exchange: Option<YamlExchange>) -> i32 {
    let (Ok(limit), Some(exchange)) = (usize::try_from(limit), exchange) else {
        return -1;
    };
    std::panic::catch_unwind(|| {
        walk_yaml(limit, |step, offset| {
            let mut key = std::ptr::null();
            let reply = exchange(step, offset, &mut key);
            if !matches!(
                step,
                YamlStep::JobKey | YamlStep::CommandKey | YamlStep::Pair
            ) {
                return reply;
            }
            if reply == 0 && key.is_null() {
                return 0;
            }
            if reply < 0 || !super::valid_span(key, reply as usize) {
                return -1;
            }
            // SAFETY: compare while pinned. Neither key nor node is retained.
            judge_inputs::yaml_key(unsafe { std::slice::from_raw_parts(key, reply as usize) })
        })
    })
    .unwrap_or(-1)
}

pub(crate) fn materialize(
    names: &[&[u16]],
    mut exchange: impl FnMut(Step, i32) -> i32,
) -> Result<(), ()> {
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
    fn command_uses_ordinal_units_and_only_ascii_assignment_names() {
        let word = |s: &str| judge_inputs::command_word(&wide(s));
        for s in ["_=", "X9=é", "z_=a=b", "A=\0"] {
            assert!(word(s).assignment);
        }
        for s in ["", "=x", "9x=", "a９=", "é=", "a-b=", "_"] {
            assert!(!word(s).assignment);
        }
        assert_eq!(word("--😀=a=b").name, 4);
        assert!(word("$x/git").git && word("$x/git").dollar);
        assert!(judge_inputs::command_word(&[0xdfff, 47, 103, 105, 116]).git);
        for s in ["Git", "notgit", r"x\git", "git/", "/git\0"] {
            assert!(!word(s).git);
        }
    }

    #[test]
    fn command_queries_stop_on_first_error_without_reading_skipped_values_or_operands() {
        use CommandQuery::*;
        let words = [
            "!",
            "time",
            "--",
            "coproc",
            "name",
            "git",
            "-p",
            "-C",
            "-",
            "-cX",
            "--git-dir=x",
            "show",
            "operand",
        ];
        let calls = [
            (Word, 0, 0),
            (Word, 1, 0),
            (Word, 2, 0),
            (Word, 3, 0),
            (Word, 4, 0),
            (Word, 5, 0),
            (Keyword, 5, 3),
            (Word, 6, 0),
            (Flag, 6, 2),
            (Word, 7, 0),
            (Flag, 7, 2),
            (Value, 7, 2),
            (Word, 9, 0),
            (Flag, 9, 3),
            (Value, 9, 3),
            (Name, 9, 3),
            (Glued, 9, 2),
            (Word, 10, 0),
            (Flag, 10, 11),
            (Value, 10, 11),
            (Name, 10, 9),
            (Word, 11, 0),
            (Verb, 11, 4),
        ];
        struct Script<'a> {
            words: &'a [&'a str],
            expected: &'a [(CommandQuery, i32, usize)],
            used: std::cell::Cell<usize>,
        }
        impl Script<'_> {
            fn accept(&self, query: CommandQuery, index: i32, len: usize) -> bool {
                let n = self.used.get();
                self.used.set(n + 1);
                if n == self.expected.len() {
                    return false;
                }
                assert_eq!(self.expected[n], (query, index, len));
                true
            }
        }
        impl CommandReader for Script<'_> {
            fn word(&self, index: i32) -> Option<CommandWord> {
                self.accept(Word, index, 0)
                    .then(|| judge_inputs::command_word(&wide(self.words[index as usize])))
            }

            fn lookup(&self, query: CommandQuery, index: i32, len: usize) -> i32 {
                if !self.accept(query, index, len) {
                    return -1;
                }
                i32::from(matches!(
                    (query, index),
                    (Flag, 6) | (Value, 7) | (Glued, 9) | (Name, 10) | (Verb, 11)
                ))
            }
        }
        for n in 0..=calls.len() {
            let reader = Script {
                words: &words,
                expected: &calls[..n],
                used: std::cell::Cell::new(0),
            };
            let answer = judge_inputs::judge_command(&reader, words.len() as i32);
            if n == calls.len() {
                assert_eq!(answer, (Dispatch::Managed, 11));
            } else {
                assert_eq!(answer, (Dispatch::Failed, calls[n].1));
            }
            assert_eq!(reader.used.get(), (n + 1).min(calls.len()));
        }
    }

    #[test]
    fn yaml_keys_are_exact_and_only_block_styles_shift_the_shell() {
        for (code, key) in ["other", "uses", "with", "command", "run", "ref"]
            .iter()
            .enumerate()
        {
            assert_eq!(judge_inputs::yaml_key(&wide(key)), code as i32 + 1);
            assert_eq!(judge_inputs::yaml_key(&wide(&key.to_uppercase())), 1);
            assert_eq!(judge_inputs::yaml_key(&wide(&format!("{key}\0"))), 1);
        }
        assert_eq!(judge_inputs::yaml_key(&[]), 1);
        assert_eq!(judge_inputs::yaml_key(&[0xd800]), 1);
        for style in 0..=6 {
            let s = YamlState {
                step: YamlStep::Style,
                uses: false,
                command: false,
                offset: 0,
            };
            let next = judge_inputs::yaml_next(s, style);
            assert_eq!(next.step, YamlStep::Shell);
            assert_eq!(next.offset, i32::from(style == 4 || style == 5));
        }
    }

    fn script(limit: usize, calls: &[(YamlStep, i32)]) {
        for stop in 0..=calls.len() {
            let mut used = 0;
            let result = walk_yaml(limit, |step, offset| {
                let (expected, reply) = calls[used];
                assert_eq!(step, expected);
                assert_eq!(offset, i32::from(step == YamlStep::Shell));
                used += 1;
                if used > stop { -1 } else { reply }
            });
            assert_eq!(used, (stop + 1).min(calls.len()));
            assert_eq!(result, if stop == calls.len() { 0 } else { -1 });
        }
    }

    #[test]
    fn job_commands_precede_pairs_and_each_fault_stops_the_walk() {
        use YamlStep::*;
        script(
            64,
            &[
                (Root, 1),
                (Root, 2),
                (First, 1),
                (Kind, 1),
                (OpenJob, 0),
                (JobKey, 5),
                (JobKey, 3),
                (SaveWith, 0),
                (JobKey, 2),
                (JobKey, 6),
                (JobKey, 0),
                (CloseJob, 0),
                (OpenWith, 1),
                (CommandKey, 4),
                (CommandScalar, 1),
                (Style, 5),
                (Shell, 0),
                (CommandKey, 0),
                (CloseWith, 0),
                (OpenMap, 0),
                (Pair, 5),
                (RunScalar, 0),
                (BadRun, 0),
                (Pair, 3),
                (Key, 0),
                (First, 1),
                (Kind, 0),
                (Value, 0),
                (First, 0),
                (Pair, 2),
                (Key, 0),
                (First, 1),
                (Kind, 0),
                (Value, 0),
                (First, 1),
                (Kind, 0),
                (Pair, 6),
                (RefScalar, 1),
                (Pattern, 1),
                (BadRef, 0),
                (Pair, 0),
                (Close, 0),
                (Root, 0),
            ],
        );
    }

    #[test]
    fn depth_precedes_identity_and_resumes_at_the_next_sibling() {
        use YamlStep::*;
        let mut calls = Vec::from([(Root, 2)]);
        for _ in 0..=64 {
            calls.extend([(First, 1), (Kind, 2), (OpenSequence, 0), (Item, 1)]);
        }
        calls.extend([(Deep, 0), (Item, 1), (Deep, 0)]);
        for _ in 0..=64 {
            calls.extend([(Item, 0), (Close, 0)]);
        }
        calls.extend([(Root, 2), (First, 0), (Root, 0)]);
        script(64, &calls);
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
