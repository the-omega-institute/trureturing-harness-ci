use crate::policy::finding::ordinal;
use crate::policy::target::{DomainFinding, DomainScope, domain_finding, domain_scope};

type Emit = extern "C" fn(i32, *const u16, i32) -> i32;

struct Address<'a> {
    scope: DomainScope,
    domain: &'a [u16],
    stratum: &'a [u16],
}

fn address(path: &[u16]) -> Option<Address<'_>> {
    // Only the first five components matter, including the component
    // after the domain. The missing component is distinct from an empty one.
    let mut parts = path.split(|unit| *unit == u16::from(b'/'));
    let first = parts.next()?;
    let second = parts.next()?;
    let third = parts.next()?;
    let fourth = parts.next()?;
    let d5 = b"D5".map(u16::from);
    let direct = first == d5;
    let (stratum, domain) = if direct {
        (second, third)
    } else {
        (third, fourth)
    };
    let scope = domain_scope(
        direct,
        first == b"Blueprint".map(u16::from),
        first == b"Evidence".map(u16::from),
        second == d5,
        if parts.next().is_some() { 5 } else { 4 },
        stratum,
    );
    (scope != DomainScope::Skip).then_some(Address {
        scope,
        domain,
        stratum,
    })
}

fn message(addr: Address<'_>, policy: &[&[u16]]) -> Option<Vec<u16>> {
    let registered = policy
        .chunks_exact(2)
        .find(|entry| ordinal(entry[0], addr.domain) == 0)
        .map(|entry| entry[1]);
    let equal = registered.is_some_and(|value| ordinal(value, addr.stratum) == 0);
    let finding = domain_finding(addr.scope, registered.is_some(), equal);
    let mut result = Vec::new();
    match finding {
        DomainFinding::None => return None,
        DomainFinding::Unknown | DomainFinding::UnknownMirror => {
            if finding == DomainFinding::UnknownMirror {
                result.extend("mirror ".encode_utf16());
            }
            result.extend("domain '".encode_utf16());
            result.extend_from_slice(addr.domain);
            result.extend("' is not controlled".encode_utf16());
        }
        DomainFinding::WrongStratum => {
            result.extend("domain ".encode_utf16());
            result.extend_from_slice(addr.domain);
            result.extend(" belongs to ".encode_utf16());
            result
                .extend_from_slice(registered.expect("wrong stratum requires a registered domain"));
            result.extend(", not ".encode_utf16());
            result.extend_from_slice(addr.stratum);
        }
    }
    Some(result)
}

/// The manifest decoder has already rejected duplicate domains and levels
/// outside S0..S4. Domain lookup is exact, independently of map iteration order.
pub(crate) fn scoped<'a>(
    paths: impl Iterator<Item = &'a String>,
    domains: &std::collections::HashMap<String, i32>,
) -> Vec<crate::source_entry::scoped::Finding> {
    let policy: Vec<Vec<u16>> = domains
        .iter()
        .flat_map(|(name, level)| {
            [
                name.encode_utf16().collect(),
                format!("S{level}").encode_utf16().collect(),
            ]
        })
        .collect();
    let policy: Vec<&[u16]> = policy.iter().map(Vec::as_slice).collect();
    paths
        .filter_map(|name| {
            let path: Vec<_> = name.encode_utf16().collect();
            let text = message(address(&path)?, &policy)?;
            Some(crate::source_entry::scoped::Finding {
                path: Some(path),
                message: Some(text),
                effect: None,
            })
        })
        .collect()
}

fn evaluate(data: &[&[u16]], files: usize, emit: Option<Emit>) -> Result<i32, ()> {
    let (paths, policy) = data.split_at_checked(files).ok_or(())?;
    let Some(emit) = emit else {
        if paths.len() != 1 || !policy.is_empty() {
            return Err(());
        }
        return Ok(i32::from(address(paths[0]).is_some()));
    };
    if policy.len() % 2 != 0 {
        return Err(());
    }
    let mut findings = 0;
    for (index, path) in paths.iter().enumerate() {
        if let Some(text) = address(path).and_then(|addr| message(addr, policy)) {
            let length = i32::try_from(text.len()).map_err(|_| ())?;
            if emit(index as i32, text.as_ptr(), length) != 0 {
                return Err(());
            }
            findings += 1;
        }
    }
    Ok(findings)
}

/// # Safety
/// The caller pins the UTF-16 strings and both tables for the entire call.
/// Snapshot paths precede alternating policy names and stratum strings.
/// The optional callback copies its message synchronously and must not unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_controlled_domains_v1(
    names: *const *const u16,
    lengths: *const i32,
    total: i32,
    files: i32,
    emit: Option<Emit>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: the caller pins all input spans until this call returns.
        let data = unsafe { super::paths(names, lengths, total) }?;
        evaluate(&data, usize::try_from(files).map_err(|_| ())?, emit)
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn scoped_domains_keep_snapshot_order_and_the_issued_mirror_label() {
        let names = [
            "D5/S0/Alpha/x",
            "Evidence/D5/S0/Alpha/y",
            "D5/S2/alpha/unknown",
            "Blueprint/D5/S3/β/other",
            "Blueprint/D5/S3/Alpha/other",
            "D5/S2/Alpha",
            "Reg/S0/Alpha/z",
            "D5/S5/Missing/o",
            "Evidence/D5/S4/β/other",
            "Blueprint/D5/S4/Delta/nested/x",
        ]
        .map(str::to_owned);
        let input = [("Delta".to_owned(), 4), ("Alpha".to_owned(), 0)];
        for domains in [
            input.clone().into_iter().collect(),
            input.into_iter().rev().collect(),
        ] {
            let rows = scoped(names.iter(), &domains);
            let expected = [
                (2, "domain 'alpha' is not controlled"),
                (3, "mirror domain 'β' is not controlled"),
                (4, "domain Alpha belongs to S0, not S3"),
                (8, "domain 'β' is not controlled"),
            ];
            assert_eq!(rows.len(), expected.len());
            for (row, (i, message)) in rows.iter().zip(expected) {
                assert_eq!(row.path, Some(wide(&names[i])));
                assert_eq!(row.message, Some(wide(message)));
                assert_eq!(row.effect, None);
            }
        }
    }

    #[test]
    fn scope_checks_the_root_depth_and_exact_stratum() {
        for path in [
            "D5/S4/A/file",
            "Evidence/D5/S0/A/nested/file",
            "Blueprint/D5/S1/A/file",
        ] {
            assert_eq!(evaluate(&[&wide(path)], 1, None), Ok(1));
        }
        for path in [
            "D5/S0/A",
            "D5/S5/A/file",
            "D5/S00/A/file",
            "d5/S1/A/file",
            "Blueprint/D5/S4/A",
            "Evidence/D4/S3/A/file",
            "Status/D5/S1/A/file",
        ] {
            assert_eq!(evaluate(&[&wide(path)], 1, None), Ok(0));
        }
    }

    #[test]
    fn names_are_ordinal_and_only_unknown_blueprints_use_the_mirror_label() {
        let policy: &[&[u16]] = &[&wide("A"), &wide("S3"), &wide("A"), &wide("S0")];
        let check = |path: &str| message(address(&wide(path)).unwrap(), policy);
        assert_eq!(check("D5/S3/A/x"), None);
        assert_eq!(
            check("Blueprint/D5/S1/A/x"),
            Some(wide("domain A belongs to S3, not S1"))
        );
        assert_eq!(
            check("Evidence/D5/S3/a/x"),
            Some(wide("domain 'a' is not controlled"))
        );
        let mut path = wide("Blueprint/D5/S3/");
        path.push(0xd800);
        path.extend(wide("/x"));
        let mut expected = wide("mirror domain '");
        expected.push(0xd800);
        expected.extend(wide("' is not controlled"));
        assert_eq!(message(address(&path).unwrap(), policy), Some(expected));
    }

    #[test]
    fn invalid_tables_and_callback_failure_do_not_advance_or_poison_the_next_call() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn stop(_: i32, _: *const u16, _: i32) -> i32 {
            CALLS.fetch_add(1, Ordering::Relaxed);
            -1
        }
        extern "C" fn accept(_: i32, _: *const u16, _: i32) -> i32 {
            0
        }
        let rows: &[&[u16]] = &[&wide("D5/S0/A/x"), &wide("D5/S1/B/y")];
        assert_eq!(evaluate(rows, 3, Some(stop)), Err(()));
        assert_eq!(evaluate(rows, 1, Some(stop)), Err(()));
        assert_eq!(evaluate(rows, 2, None), Err(()));
        assert_eq!(evaluate(rows, 2, Some(stop)), Err(()));
        assert_eq!(CALLS.load(Ordering::Relaxed), 1);
        assert_eq!(evaluate(rows, 2, Some(accept)), Ok(2));
        assert_eq!(evaluate(&[], 0, Some(accept)), Ok(0));
    }
}
