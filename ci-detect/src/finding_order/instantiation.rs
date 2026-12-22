use crate::policy::finding::{self, TheoryStep};

type Digit = extern "C" fn(u16) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32) -> i32;
type Result<T> = std::result::Result<T, ()>;

fn uninstantiated<'a>(
    path: &'a [u16],
    digit: &mut impl FnMut(u16) -> Result<bool>,
) -> Result<Option<&'a [u16]>> {
    let (start, end) = finding::theory_bounds(
        path,
        &b"Blueprint/".map(u16::from),
        &b"Evidence/".map(u16::from),
    );
    let theory = &path[start..end];
    let mut step = finding::theory_start(
        theory,
        &b"Metallic".map(u16::from),
        &b"Moduli".map(u16::from),
    );
    loop {
        match step {
            TheoryStep::Skip => return Ok(None),
            TheoryStep::Report => return Ok(Some(theory)),
            TheoryStep::Digit(i) => {
                // char.IsDigit(char) sees individual UTF-16 units, never a scalar pair.
                step = finding::theory_digit(i, theory.len(), digit(theory[i])?);
            }
        }
    }
}

// Scope asks about one artifact without requesting a diagnostic. The current
// rule uses the same selection and retains the snapshot's enumeration order.
fn evaluate(paths: &[&[u16]], digit: Digit, emit: Option<Emit>) -> Result<i32> {
    let mut matches = 0;
    let mut classify = |unit| match digit(unit) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(()),
    };
    for (index, path) in paths.iter().enumerate() {
        if let Some(theory) = uninstantiated(path, &mut classify)? {
            if let Some(emit) = emit {
                let mut message = theory.to_vec();
                message.extend(" 未实例化(压力未至,D5-T0009)".encode_utf16());
                let len = i32::try_from(message.len()).map_err(|_| ())?;
                if emit(index as i32, message.as_ptr(), len) != 0 {
                    return Err(());
                }
            }
            matches += 1;
        }
    }
    Ok(matches)
}

/// # Safety
/// The managed caller pins all path buffers and both tables until return.
/// The synchronous callbacks must not unwind or retain the message pointer.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_instantiation_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    digit: Option<Digit>,
    emit: Option<Emit>,
) -> i32 {
    if emit.is_none() && count != 1 {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: the borrowed inventory is used only inside this invocation.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        evaluate(&paths, digit.ok_or(())?, emit)
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_is_selected_once_and_only_digit_candidates_request_facts() {
        for (path, matched) in [
            ("", None),
            ("Blueprint", None),
            ("Evidence", None),
            ("Blueprint/Metallic/other", Some("Metallic")),
            ("Evidence/Moduli", Some("Moduli")),
            ("Moduli/D5", Some("Moduli")),
            ("Blueprint/Evidence/Metallic", None),
            ("blueprint/Metallic", None),
            ("D", None),
            ("Evidence/D5/a", None),
        ] {
            let value: Vec<_> = path.encode_utf16().collect();
            let selected =
                uninstantiated(&value, &mut |_| panic!("unexpected digit query")).unwrap();
            assert_eq!(
                selected.map(|s| String::from_utf16(s).unwrap()),
                matched.map(str::to_owned)
            );
        }
    }

    #[test]
    fn uses_the_supplied_character_answers_until_the_first_rejection() {
        let path: Vec<_> = "Blueprint/D05/9".encode_utf16().collect();
        let mut seen = Vec::new();
        let theory = uninstantiated(&path, &mut |unit| {
            seen.push(unit);
            Ok(true)
        })
        .unwrap();
        assert_eq!(seen, [48, 53]);
        assert_eq!(theory, Some(&path[10..13]));
        let non_bmp: Vec<_> = "D\u{1d7d3}9".encode_utf16().collect();
        seen.clear();
        assert_eq!(
            uninstantiated(&non_bmp, &mut |unit| {
                seen.push(unit);
                Ok(false)
            }),
            Ok(None)
        );
        assert_eq!(seen, [non_bmp[1]]);
        assert!(uninstantiated(&path, &mut |_| Err(())).is_err());
    }

    #[test]
    fn failed_emit_stops_before_later_paths_and_next_call_recovers() {
        use std::cell::Cell;
        thread_local! { static QUERIES: Cell<usize> = const { Cell::new(0) }; }
        extern "C" fn digit(_: u16) -> i32 {
            QUERIES.set(QUERIES.get() + 1);
            1
        }
        extern "C" fn fail(_: i32, _: *const u16, _: i32) -> i32 {
            -1
        }
        let first: Vec<_> = "Metallic".encode_utf16().collect();
        let later: Vec<_> = "D7".encode_utf16().collect();
        assert_eq!(evaluate(&[&first, &later], digit, Some(fail)), Err(()));
        assert_eq!(QUERIES.get(), 0);
        assert_eq!(evaluate(&[&later], digit, None), Ok(1));
        assert_eq!(QUERIES.get(), 1);
    }
}
