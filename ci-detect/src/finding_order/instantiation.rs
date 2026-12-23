use crate::policy::finding::{self, TheoryStep};
use crate::source_entry::scoped::Finding;
use unicode_general_category::{GeneralCategory, get_general_category};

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

fn message(theory: &[u16]) -> Vec<u16> {
    let mut text = theory.to_vec();
    text.extend(" 未实例化(压力未至,D5-T0009)".encode_utf16());
    text
}

// The issued callback receives one System.Char. Neither surrogate of a
// supplementary decimal digit belongs to the DecimalDigitNumber category.
fn decimal_unit(unit: u16) -> bool {
    char::from_u32(u32::from(unit))
        .is_some_and(|ch| get_general_category(ch) == GeneralCategory::DecimalNumber)
}

/// SL-021 uses all current file keys in snapshot order, independent of
/// report membership, material registration and file contents.
pub(crate) fn scoped<'a>(
    paths: impl Iterator<Item = &'a String>,
) -> std::result::Result<Vec<Finding>, String> {
    let mut rows = Vec::new();
    for path in paths {
        let path: Vec<u16> = path.encode_utf16().collect();
        if let Some(theory) = uninstantiated(&path, &mut |unit| Ok(decimal_unit(unit)))
            .map_err(|()| "invalid native instantiation result")?
        {
            rows.push(Finding {
                message: Some(message(theory)),
                path: Some(path),
                effect: None,
            });
        }
    }
    Ok(rows)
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
                let message = message(theory);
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
    fn scoped_checks_one_exact_component_in_file_order() {
        let paths = [
            "Moduli",
            "D5/Metallic",
            "Blueprint/Metallic/x",
            "Blueprint/Evidence/Moduli/x",
            "Evidence/D05/y",
            "Evidence/D5",
            "blueprint/D6/x",
            "D0",
            "D0/a",
            "Metallic.lean",
            "Config/D2",
            "D4/config.json",
        ]
        .map(str::to_owned);
        let expected = [
            (0, "Moduli"),
            (2, "Metallic"),
            (4, "D05"),
            (7, "D0"),
            (8, "D0"),
            (11, "D4"),
        ];
        let rows = crate::finding_order::scoped_instantiation(paths.iter()).unwrap();
        assert_eq!(rows.len(), expected.len());
        for (row, (index, name)) in rows.iter().zip(expected) {
            assert_eq!(row.path, Some(paths[index].encode_utf16().collect()));
            assert_eq!(
                row.message,
                Some(
                    format!("{name} 未实例化(压力未至,D5-T0009)")
                        .encode_utf16()
                        .collect()
                )
            );
            assert_eq!(row.effect, None);
        }
        assert!(scoped(std::iter::empty()).unwrap().is_empty());
    }

    #[test]
    fn scoped_uses_decimal_utf16_units_and_exempts_only_ascii_d5() {
        for (theory, hit) in [
            ("D", false),
            ("D5", false),
            ("D５", true),
            ("D٥", true),
            ("D0५５", true),
            ("D𝟝", false),
            ("D1𝟝9", false),
            ("D²", false),
            ("DⅥ", false),
            ("D5\n", false),
            ("D05", true),
            ("D50", true),
            ("d05", false),
        ] {
            let path = format!("Evidence/{theory}/x");
            assert_eq!(
                scoped(std::iter::once(&path)).unwrap().len(),
                usize::from(hit),
                "{path}"
            );
        }
        assert!(!decimal_unit(0xd835));
        assert!(!decimal_unit(0xdfdd));
    }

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
