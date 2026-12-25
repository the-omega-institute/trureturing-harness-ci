use crate::policy::constructor_budget::{sources, violations};

type Scan = extern "C" fn(i32, *mut i32, i32) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32) -> i32;

fn evaluate(
    paths: &[&[u16]],
    kinds: &[&[u16]],
    mut scan: impl FnMut(i32, &mut [i32]) -> Result<bool, ()>,
    mut emit: impl FnMut(i32, Vec<u16>) -> Result<(), ()>,
) -> Result<i32, ()> {
    // Select the entire snapshot before asking for the first file. This
    // rule has neither a changed-path filter nor an ordinal path sort.
    let selected = sources(
        paths,
        &b"Blueprint/".map(u16::from),
        &b".md".map(u16::from),
        &b".scribe.cs".map(u16::from),
    );
    let mut findings = 0i32;
    for index in selected {
        let mut counts = vec![0i32; kinds.len()];
        if !scan(index, &mut counts)? {
            continue;
        }
        for (kind, count) in violations(&counts) {
            let mut message: Vec<u16> = "legacy Scribe constructor ".encode_utf16().collect();
            message.extend_from_slice(kinds[kind]);
            message.extend(format!(" is present {count} time(s); ").encode_utf16());
            message.extend(
                "the Scribe migration retired it; use the report-derived interface".encode_utf16(),
            );
            emit(index, message)?;
            findings = findings.checked_add(1).ok_or(())?;
        }
    }
    Ok(findings)
}

// Enum.GetValues<ScribeLegacyConstructor>() in numeric order.
const KINDS: [&str; 8] = [
    "DescribeTheorem",
    "DescribeDefinition",
    "DescribeProposition",
    "DescribeLemma",
    "LeanTheorem",
    "LeanDeclarationRefCreate",
    "Header",
    "UnassessedProvenance",
];

pub(crate) fn scoped<'a>(
    names: impl Iterator<Item = &'a String>,
    mut scan: impl FnMut(&str) -> Result<Option<[i32; 8]>, String>,
) -> Result<Vec<crate::source_entry::scoped::Finding>, String> {
    use crate::source_entry::scoped::Finding;
    const INVALID: &str = "invalid native constructor budget result";
    let names: Vec<_> = names.collect();
    if names.len() > i32::MAX as usize - KINDS.len() {
        return Err(INVALID.into());
    }
    let paths: Vec<Vec<_>> = names
        .iter()
        .map(|name| name.encode_utf16().collect())
        .collect();
    let views: Vec<_> = paths.iter().map(Vec::as_slice).collect();
    let kinds = KINDS.map(|name| name.encode_utf16().collect::<Vec<_>>());
    let mut findings = Vec::new();
    let mut failure = None;
    let result = evaluate(
        &views,
        &kinds.each_ref().map(Vec::as_slice),
        |index, counts| {
            let Some(row) = scan(names[index as usize]).map_err(|e| failure = Some(e))? else {
                return Ok(false);
            };
            counts.copy_from_slice(&row);
            Ok(true)
        },
        |index, message| {
            findings.push(Finding {
                path: Some(paths[index as usize].clone()),
                message: Some(message),
                effect: None,
            });
            Ok(())
        },
    );
    result.map_err(|()| failure.unwrap_or_else(|| INVALID.to_owned()))?;
    Ok(findings)
}

/// # Safety
/// The caller pins the pointer and length tables and each UTF-16 string
/// through this call. Scan writes at most the supplied number of counts.
/// Both callbacks are synchronous and must not retain pointers or unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_constructor_budget_v1(
    names: *const *const u16,
    lengths: *const i32,
    total: i32,
    files: i32,
    scan: Option<Scan>,
    emit: Option<Emit>,
) -> i32 {
    if files < 0 || files >= total {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: all table entries are pinned until this frame returns.
        let data = unsafe { super::paths(names, lengths, total) }?;
        let (paths, kinds) = data.split_at(files as usize);
        let scan = scan.ok_or(())?;
        let emit = emit.ok_or(())?;
        let width = i32::try_from(kinds.len()).map_err(|_| ())?;
        evaluate(
            paths,
            kinds,
            |index, counts| match scan(index, counts.as_mut_ptr(), width) {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(()),
            },
            |index, message| {
                let len = i32::try_from(message.len()).map_err(|_| ())?;
                (emit(index, message.as_ptr(), len) == 0)
                    .then_some(())
                    .ok_or(())
            },
        )
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn lexical_sources_keep_original_indices_even_for_empty_or_non_scalar_stems() {
        let mut paths = [
            "Blueprint/Z.scribe.cs",
            "Blueprint/.scribe.cs",
            "Blueprint/z.scribe.cs.md",
            "Blueprint/dir/A.md.scribe.cs",
            "blueprint/A.scribe.cs",
            "Blueprint/A.scribe.CS",
            "Docs/Blueprint/A.scribe.cs",
            "Blueprint/A.scribe.cs",
        ]
        .map(units);
        paths[7][10] = 0xd800;
        let views = paths.each_ref().map(Vec::as_slice);
        assert_eq!(
            sources(
                &views,
                &units("Blueprint/"),
                &units(".md"),
                &units(".scribe.cs")
            ),
            [0, 1, 3, 7]
        );
    }

    #[test]
    fn one_row_per_positive_kind_retains_original_multiplicity() {
        assert!(violations(&[0; 8]).is_empty());
        assert_eq!(
            violations(&[0, 12, 0, 1, 0, -1, 0, i32::MAX]),
            [(1, 12), (3, 1), (7, i32::MAX)]
        );
    }

    #[test]
    fn missing_owner_and_failed_scan_or_emit_never_advance_past_their_boundary() {
        thread_local! {
            static STEP: Cell<usize> = const { Cell::new(0) };
            static FAIL: Cell<usize> = const { Cell::new(0) };
        }
        fn advance() -> usize {
            let step = STEP.get();
            STEP.set(step + 1);
            step
        }
        extern "C" fn scan(index: i32, counts: *mut i32, width: i32) -> i32 {
            let step = advance();
            if step == FAIL.get() || width != 2 {
                return -1;
            }
            let row = match (step, index) {
                (0, 0) => return 0,
                (1, 2) => [2, 1],
                (4, 3) => [0, 4],
                _ => return -1,
            };
            // SAFETY: the caller supplied two writable slots for this scan.
            unsafe {
                std::ptr::copy_nonoverlapping(row.as_ptr(), counts, 2);
            }
            1
        }
        extern "C" fn emit(index: i32, ptr: *const u16, length: i32) -> i32 {
            let step = advance();
            if step == FAIL.get() {
                return -1;
            }
            let expected = match (step, index) {
                (2, 2) => "First is present 2",
                (3, 2) => "Second is present 1",
                (5, 3) => "Second is present 4",
                _ => return -1,
            };
            // SAFETY: the caller lends a UTF-16 message until return.
            let message = unsafe { std::slice::from_raw_parts(ptr, length as usize) };
            if message.starts_with(&units(&format!(
                "legacy Scribe constructor {expected} time(s); "
            ))) {
                0
            } else {
                -1
            }
        }
        let data = [
            "Blueprint/Z.scribe.cs",
            "Other",
            "Blueprint/C.scribe.cs",
            "Blueprint/A.scribe.cs",
            "First",
            "Second",
        ]
        .map(units);
        let names = data.each_ref().map(|s| s.as_ptr());
        let sizes = data.each_ref().map(|s| s.len() as i32);
        for failure in 0..=6 {
            STEP.set(0);
            FAIL.set(failure);
            // SAFETY: the tables and strings outlive the synchronous callbacks.
            let result = unsafe {
                trureturing_constructor_budget_v1(
                    names.as_ptr(),
                    sizes.as_ptr(),
                    6,
                    4,
                    Some(scan),
                    Some(emit),
                )
            };
            assert_eq!(result, if failure == 6 { 3 } else { -1 });
            assert_eq!(STEP.get(), (failure + 1).min(6));
        }
    }
}
