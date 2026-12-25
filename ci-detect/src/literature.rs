use crate::finding_order::valid_span;
use crate::policy::literature::{self, Answer, Step};
use std::collections::HashSet;

type Exchange = extern "C" fn(Step, *mut *const u16) -> i32;
type Result<T> = std::result::Result<T, ()>;

struct Reader(Exchange);

impl QueryReader<()> for Reader {
    fn flag(&mut self, step: Step) -> Result<bool> {
        let mut ptr = std::ptr::null();
        match (self.0)(step, &mut ptr) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(()),
        }
    }

    fn text(&mut self, step: Step) -> Result<Option<Vec<u16>>> {
        let mut ptr = std::ptr::null();
        match (self.0)(step, &mut ptr) {
            -1 => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(ptr, n as usize) => {
                // SAFETY: the caller pins the original UTF-16 until the next exchange.
                let units = unsafe { std::slice::from_raw_parts(ptr, n as usize) };
                Ok(Some(units.to_vec()))
            }
            _ => Err(()),
        }
    }
}

// The installed callback and scoped snapshots share the same verified steps.
pub(crate) trait QueryReader<E> {
    fn flag(&mut self, step: Step) -> std::result::Result<bool, E>;
    fn text(&mut self, step: Step) -> std::result::Result<Option<Vec<u16>>, E>;

    fn run(&mut self) -> std::result::Result<(), E> {
        let mut ids = HashSet::new();
        let mut parsed = false;
        let mut step = Step::Document;
        while step != Step::Done {
            let answer = match step {
                Step::Id => match self.text(step)? {
                    None => Answer::Absent,
                    Some(id) => answer(literature::code(&id, true) && ids.insert(id)),
                },
                // The GID reader returns the rejected surface, or no text on success.
                Step::Gid => match self.text(step)? {
                    None => Answer::Yes,
                    Some(value) if literature::needs_tag(&value) => Answer::Untagged,
                    Some(_) => Answer::No,
                },
                Step::Pending => match self.text(step)? {
                    None => Answer::Absent,
                    Some(value) => answer(literature::code(&value, false)),
                },
                Step::Arxiv => answer(self.text(step)?.as_deref().is_some_and(literature::arxiv)),
                _ => answer(self.flag(step)?),
            };
            parsed = literature::parsed_target(step, answer, parsed);
            step = literature::advance(step, answer, parsed);
        }
        Ok(())
    }
}

fn answer(yes: bool) -> Answer {
    if yes { Answer::Yes } else { Answer::No }
}

/// # Safety
/// Exchange must remain callable synchronously without unwinding. A returned
/// string must be readable for its declared length until the next exchange.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_literature_v1(exchange: Option<Exchange>) -> i32 {
    let Some(exchange) = exchange else { return -1 };
    match std::panic::catch_unwind(|| Reader(exchange).run()) {
        Ok(Ok(())) => 0,
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Script {
        rows: Vec<(Step, i32, Vec<u16>)>,
        calls: Vec<Step>,
    }

    thread_local! { static SCRIPT: RefCell<Script> = RefCell::default(); }

    extern "C" fn exchange(step: Step, out: *mut *const u16) -> i32 {
        SCRIPT.with_borrow_mut(|script| {
            let i = script.calls.len();
            script.calls.push(step);
            let Some((expected, result, text)) = script.rows.get(i) else {
                return -2;
            };
            if *expected != step {
                return -2;
            }
            // SAFETY: the caller lends one pointer slot and rows survive the call.
            unsafe { *out = text.as_ptr() };
            *result
        })
    }

    fn replay(rows: &[(Step, i32, &str)], status: i32) {
        SCRIPT.set(Script {
            rows: rows
                .iter()
                .map(|&(step, flag, text)| {
                    let data: Vec<_> = text.encode_utf16().collect();
                    let result = if data.is_empty() {
                        flag
                    } else {
                        data.len() as i32
                    };
                    (step, result, data)
                })
                .collect(),
            calls: Vec::new(),
        });
        // SAFETY: exchange returns only synchronous, stable test data.
        assert_eq!(unsafe { trureturing_literature_v1(Some(exchange)) }, status);
        assert_eq!(
            SCRIPT.take().calls,
            rows.iter().map(|r| r.0).collect::<Vec<_>>()
        );
    }

    #[test]
    fn document_and_row_failures_stop_immediately_then_recover() {
        replay(&[(Document, 0, ""), (MissingDocument, 1, "")], 0);
        replay(&[(Document, 1, ""), (Parse, 0, ""), (ParseError, 1, "")], 0);
        let rows = [
            (Document, 1, ""),
            (Parse, 1, ""),
            (Queries, 1, ""),
            (Tasks, 1, ""),
            (Next, 1, ""),
            (Id, -1, ""),
            (MissingId, 1, ""),
            (Next, 1, ""),
            (Id, 0, "D5-Q0001"),
            (Target, 1, ""),
            (Gid, -1, ""),
            (Source, 1, ""),
            (Path, 1, ""),
            (SourceFile, 0, ""),
            (MissingSource, 1, ""),
            (Pending, 0, "D5-T0001"),
            (Known, 1, ""),
            (Next, 1, ""),
            (Id, 0, "D5-Q0001"),
            (BadId, 1, ""),
            (Target, 0, ""),
            (MissingGid, 1, ""),
            (Source, 0, ""),
            (Pending, -1, ""),
            (Doi, 1, ""),
            (Next, 0, ""),
        ];
        for i in 0..rows.len() {
            let mut prefix = rows[..=i].to_vec();
            prefix[i] = (rows[i].0, -2, "");
            replay(&prefix, -1);
        }
        replay(&rows, 0);
    }

    #[test]
    fn regex_end_and_version_are_defined_on_utf16_units() {
        let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        for s in ["D5-Q0001", "D5-Q0001\n"] {
            assert!(literature::code(&units(s), true));
            assert!(!literature::code(&units(s), false));
        }
        for s in ["D5-Q0001\r\n", "D5-Q0001\n\n", "D5-Q０００１", "d5-q0001"] {
            assert!(!literature::code(&units(s), true));
        }
        for s in ["arXiv:1111.2222", "ARXIV:1111.22222V0001\n", "0000.0000v1"] {
            assert!(literature::arxiv(&units(s)));
        }
        for s in [
            "1111.222222",
            "1111.2222v",
            "1111.2222V1\r\n",
            "1111.2222v１",
        ] {
            assert!(!literature::arxiv(&units(s)));
        }
        let mut surrogate = units("1111.2222v0");
        surrogate.push(0xd800);
        assert!(!literature::arxiv(&surrogate));
    }
}
