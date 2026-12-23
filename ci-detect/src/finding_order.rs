use crate::coordinates::{Exchange, Issue, PathRule};
use crate::policy::{blueprint, finding};
use std::{mem, ptr, slice};

pub(crate) mod anchor_references;
pub(crate) mod blueprint_stems;
mod constructor_budget;
pub(crate) use constructor_budget::scoped as scoped_constructor_budget;
mod domains;
pub(crate) use domains::scoped as scoped_domains;
mod frozen;
pub(crate) use frozen::evaluate as run_frozen;
mod hearts_delta;
pub(crate) use hearts_delta::delta as run_hearts_delta;
pub(crate) mod judge_inputs;
mod ledger_scan;
pub(crate) use ledger_scan::walk as ledger_walk;
mod module_state;
pub(crate) use module_state::run as run_module_state;
mod stratum_imports;
pub(crate) use stratum_imports::scoped as scoped_stratum_imports;
mod utility_selection;

pub(crate) fn valid_span<T>(data: *const T, len: usize) -> bool {
    !data.is_null()
        && data.is_aligned()
        && len <= isize::MAX as usize / mem::size_of::<T>()
        && data.addr().checked_add(len * mem::size_of::<T>()).is_some()
}

// SAFETY: The caller must keep both tables and all path buffers pinned
// and readable for the lifetime of the returned views.
unsafe fn paths<'a>(
    data: *const *const u16,
    lengths: *const i32,
    count: i32,
) -> Result<Vec<&'a [u16]>, ()> {
    let count = usize::try_from(count).map_err(|_| ())?;
    if count == 0 {
        return Ok(Vec::new());
    }
    if !valid_span(data, count) || !valid_span(lengths, count) {
        return Err(());
    }
    // SAFETY: Both tables have count entries, checked above.
    let (pointers, sizes) = unsafe {
        (
            slice::from_raw_parts(data, count),
            slice::from_raw_parts(lengths, count),
        )
    };
    pointers
        .iter()
        .zip(sizes)
        .map(|(&pointer, &size)| {
            if size < 0 || !valid_span(pointer, size as usize) {
                return Err(());
            }
            // SAFETY: Each pinned name is borrowed separately for its own length.
            Ok(unsafe { slice::from_raw_parts(pointer, size as usize) })
        })
        .collect()
}

mod instantiation;
pub(crate) use instantiation::scoped as scoped_instantiation;

fn ordered(paths: &[&[u16]], mode: u32) -> Vec<i32> {
    let kinds: Vec<_> = paths
        .iter()
        .map(|units| {
            if mode == 1 {
                crate::gid::blueprint_file(&String::from_utf16_lossy(units))
            } else {
                0
            }
        })
        .collect();
    let mut indices = finding::select(mode, &kinds);
    // Stable OrderBy uses the original units even for unpaired surrogates.
    indices.sort_by(|&a, &b| finding::ordinal(paths[a as usize], paths[b as usize]).cmp(&0));
    indices
}

/// # Safety
/// Pin both input tables and each UTF-16 buffer for the entire call. Each
/// input span must be readable in one allocation. The caller supplies a
/// disjoint writable output buffer for capacity indices. No pointer escapes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_finding_order_v1(
    mode: u32,
    data: *const *const u16,
    lengths: *const i32,
    count: i32,
    out: *mut i32,
    capacity: i32,
) -> i32 {
    if mode > 1 || count < 0 || capacity < 0 {
        return -1;
    }
    if count == 0 {
        return 0;
    }
    if capacity > 0 && !valid_span(out, capacity as usize) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: The caller pins all borrowed data through this invocation.
        let Ok(names) = (unsafe { paths(data, lengths, count) }) else {
            return -1;
        };
        let indices = ordered(&names, mode);
        if indices.len() > capacity as usize {
            return -1;
        }
        if !indices.is_empty() {
            // SAFETY: The complete result fits the checked, disjoint caller buffer.
            unsafe { ptr::copy_nonoverlapping(indices.as_ptr(), out, indices.len()) };
        }
        i32::try_from(indices.len()).unwrap_or(-1)
    })
    .unwrap_or(-1)
}

fn evaluate(
    mode: u32,
    names: &[&[u16]],
    exchange: Exchange,
    severity: i32,
    effect: i32,
) -> Result<(), ()> {
    evaluate_with(
        mode,
        names,
        &|event, index, x, y, mut first, mut second| {
            let code = exchange(
                event,
                index,
                x.as_ptr(),
                i32::try_from(x.len()).map_err(|_| ())?,
                y.as_ptr(),
                i32::try_from(y.len()).map_err(|_| ())?,
                &mut first,
                &mut second,
            );
            Ok((u32::try_from(code).map_err(|_| ())?, first, second))
        },
        severity,
        effect,
    )
}

pub(crate) fn evaluate_with(
    mode: u32,
    names: &[&[u16]],
    exchange: &crate::coordinates::Facts<'_>,
    severity: i32,
    effect: i32,
) -> Result<(), ()> {
    let rule = |index| PathRule {
        index,
        exchange,
        severity,
        effect,
    };
    if mode == 0 {
        if let Some(issue) = rule(0).validate(names[0])? {
            rule(0).emit(issue)?;
        }
        return Ok(());
    }
    if mode & 1 != 0 {
        for index in ordered(names, 0) {
            let path = rule(index);
            if path.selected()?
                && let Some(issue) = path.validate(names[index as usize])?
            {
                path.emit(issue)?;
            }
        }
    }
    if mode & 2 != 0 {
        // Composition is a separate pass over the original inventory. Its
        // first scope hit enables all additional projects, even earlier ones.
        let projects = ordered(names, 1);
        let mut inspected = 0;
        let mut hit = false;
        loop {
            match blueprint::composition(projects.len(), inspected, hit) {
                0 => break,
                1 => {
                    hit = rule(projects[inspected]).selected()?;
                    inspected += 1;
                }
                2 => {
                    for &index in &projects[1..] {
                        rule(index).emit(Issue::Composition)?;
                    }
                    break;
                }
                _ => return Err(()),
            }
        }
    }
    Ok(())
}

/// Mode 0 validates one name. Bits 1 and 2 select the local and interaction
/// passes respectively. Results are delivered once, without buffer retries.
///
/// # Safety
/// Pin the same tables and UTF-16 buffers as for finding order. The callback
/// must be valid through the call, copy borrowed UTF-8 arguments synchronously,
/// write only to the two supplied integers and never unwind into Rust.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_path_rule_v1(
    mode: u32,
    data: *const *const u16,
    lengths: *const i32,
    count: i32,
    severity: i32,
    effect: i32,
    exchange: Option<Exchange>,
) -> i32 {
    if mode > 3 || (mode == 0 && count != 1) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: All views are dropped before the owner unpins the tables.
        let names = unsafe { paths(data, lengths, count) }?;
        evaluate(mode, &names, exchange.ok_or(())?, severity, effect)
    })
    .ok()
    .and_then(Result::ok)
    .map_or(-1, |()| 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinates::Event::{self, *};
    use std::cell::RefCell;

    thread_local! {
        static CALLS: RefCell<Vec<(Event, i32)>> = const { RefCell::new(Vec::new()) };
    }

    extern "C" fn facts(
        event: Event,
        index: i32,
        _: *const u8,
        size: i32,
        _: *const u8,
        _: i32,
        first: *mut i32,
        _: *mut i32,
    ) -> i32 {
        CALLS.with_borrow_mut(|calls| calls.push((event, index)));
        match event {
            Scope => 1,
            Match => {
                // SAFETY: query supplies a writable integer. Only the original
                // paths have a FILEMAP row, not the derived Reg owner.
                unsafe { *first = i32::from(size == 0) };
                0
            }
            Artifact => 1, // known kind, unknown selector
            Domain => -1,  // lookup exception
            Shape | Policy => 0,
            _ => -1,
        }
    }

    fn invoke(mode: u32, names: &[&str]) -> (i32, Vec<(Event, i32)>) {
        let names: Vec<_> = names.iter().map(|s| units(s)).collect();
        let pointers: Vec<_> = names.iter().map(|s| s.as_ptr()).collect();
        let lengths: Vec<_> = names.iter().map(|s| s.len() as i32).collect();
        // SAFETY: The buffers and both tables are live until the call returns.
        let status = unsafe {
            trureturing_path_rule_v1(
                mode,
                pointers.as_ptr(),
                lengths.as_ptr(),
                names.len() as i32,
                1,
                0,
                Some(facts),
            )
        };
        (status, CALLS.take())
    }

    #[test]
    fn scalar_looks_up_owner_without_scope_and_checks_selector_before_domain() {
        assert_eq!(
            invoke(0, &["Reg/D5/X_Assumptions/Ring.lean"]),
            (0, vec![(Match, 0), (Match, 0), (Shape, 0)])
        );
        assert_eq!(
            invoke(0, &["Evidence/D5/S0/Carrier/Ring.unknown.json"]),
            (0, vec![(Match, 0), (Artifact, 0), (Policy, 0)])
        );
        assert_eq!(invoke(0, &[]), (-1, vec![]));
        assert_eq!(invoke(4, &["D5/S0/Carrier/Ring.lean"]), (-1, vec![]));
    }

    #[test]
    fn failed_fact_stops_before_later_paths_and_composition() {
        let names = [
            "Reg/Support/A.lean",
            "Blueprint/B.csproj",
            "D5/S0/Carrier/Ring.lean",
            "Blueprint/A.csproj",
        ];
        assert_eq!(
            invoke(3, &names),
            (
                -1,
                vec![
                    (Scope, 3),
                    (Match, 3),
                    (Scope, 1),
                    (Match, 1),
                    (Scope, 2),
                    (Match, 2),
                    (Domain, 2),
                ]
            )
        );
        assert_eq!(invoke(2, &names), (0, vec![(Scope, 3), (Policy, 1)]));
    }

    fn units(value: &str) -> Vec<u16> {
        value.encode_utf16().collect()
    }

    fn call(mode: u32, values: &[&[u16]], output: &mut [i32]) -> i32 {
        let pointers: Vec<_> = values.iter().map(|value| value.as_ptr()).collect();
        let lengths: Vec<_> = values.iter().map(|value| value.len() as i32).collect();
        unsafe {
            trureturing_finding_order_v1(
                mode,
                pointers.as_ptr(),
                lengths.as_ptr(),
                values.len() as i32,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    }

    #[test]
    fn mode_zero_uses_utf16_ordinal_and_stable_ties() {
        let values = [units("z"), units("A"), units("𐀀"), units("A")];
        let refs: Vec<_> = values.iter().map(Vec::as_slice).collect();
        let mut output = [0; 4];
        assert_eq!(call(0, &refs, &mut output), 4);
        assert_eq!(output, [1, 3, 0, 2]);
    }

    #[test]
    fn mode_one_keeps_only_direct_projects() {
        let values = [
            units("Blueprint/Z.csproj"),
            units("Blueprint/Program.cs"),
            units("Blueprint/A.csproj"),
            units("Blueprint/D5/A.csproj"),
        ];
        let refs: Vec<_> = values.iter().map(Vec::as_slice).collect();
        let mut output = [0; 4];
        assert_eq!(call(1, &refs, &mut output), 2);
        assert_eq!(&output[..2], &[2, 0]);
    }

    #[test]
    fn malformed_requests_and_limits_return_minus_one() {
        let value = units("A");
        let pointers = [value.as_ptr()];
        let lengths = [1_i32];
        let mut output = [0_i32];
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    2,
                    pointers.as_ptr(),
                    lengths.as_ptr(),
                    1,
                    output.as_mut_ptr(),
                    1,
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                    std::ptr::null_mut(),
                    0,
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    0,
                    pointers.as_ptr(),
                    lengths.as_ptr(),
                    1,
                    output.as_mut_ptr(),
                    0,
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                trureturing_finding_order_v1(
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                )
            },
            0
        );
    }

    #[test]
    fn repeated_short_paths_have_no_aggregate_limit() {
        let path = units("Blueprint/A.csproj");
        let count = (1 << 20) + 1;
        assert!(path.len() * count > 16 << 20);
        let refs = vec![path.as_slice(); count];
        let mut output = vec![-1; count];
        assert_eq!(call(0, &refs, &mut output), count as i32);
        assert!(output.iter().copied().eq(0..count as i32));
    }
}
