use crate::policy::lean_closure;

mod findings;
pub(crate) use findings::scoped_findings;
pub(crate) const AXIOM_DEBT: &str = "D5/X_Assumptions/AxiomDebt.lean";
mod generality;
pub(crate) use generality::scoped as scoped_generality;
mod registration;
pub(crate) use registration::scoped as scoped_registration_imports;

fn member(path: &[u16]) -> bool {
    let starts = |s: &str| path.iter().copied().take(s.len()).eq(s.encode_utf16());
    lean_closure::report_member(
        path.iter().copied().eq("Trureturing.lean".encode_utf16()),
        starts("D5/"),
        starts("Reg/"),
        path.ends_with(&b".lean".map(u16::from)),
    )
}

/// # Safety
/// The caller pins length UTF-16 units in one allocation for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_lean_field_v1(
    mode: i32,
    value: *const u16,
    length: i32,
) -> i32 {
    let units = if length == 0 {
        &[][..]
    } else if length < 0 || !crate::finding_order::valid_span(value, length as usize) {
        return -1;
    } else {
        unsafe { std::slice::from_raw_parts(value, length as usize) }
    };
    i32::from(match mode {
        0 => member(units),
        1 => lean_closure::nonblank(units),
        2 => lean_closure::address(units),
        _ => return -1,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_lean_prerequisites_v1(source: u8, report: u8, bytes: u8) -> i32 {
    if source | report | bytes > 1 {
        return -1;
    }
    lean_closure::prerequisites(source == 1, report == 1, bytes == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(mode: i32, text: &str) -> i32 {
        let units: Vec<_> = text.encode_utf16().collect();
        unsafe { trureturing_lean_field_v1(mode, units.as_ptr(), units.len() as i32) }
    }

    #[test]
    fn membership_and_prerequisite_order() {
        for name in ["D5/A.lean", "Reg/A.lean", "Trureturing.lean", "D5/.lean"] {
            assert_eq!(check(0, name), 1);
        }
        for name in ["", "Reg.lean", "d5/A.lean", "D5/A.Lean", "Other/A.lean"] {
            assert_eq!(check(0, name), 0);
        }
        for i in 0..8 {
            assert_eq!(
                trureturing_lean_prerequisites_v1(i & 1, (i >> 1) & 1, i >> 2),
                [1, 2, 1, 3, 1, 2, 1, 0][i as usize]
            );
        }
        assert_eq!(trureturing_lean_prerequisites_v1(2, 1, 1), -1);
    }

    #[test]
    fn unicode_and_address_validation() {
        for unit in 0..=u16::MAX {
            let blank = char::from_u32(unit.into()).is_some_and(char::is_whitespace);
            assert_eq!(
                unsafe { trureturing_lean_field_v1(1, &unit, 1) },
                i32::from(!blank)
            );
        }
        let address = format!("sha256:{}", "a1".repeat(32));
        assert_eq!(check(2, &address), 1);
        assert_eq!(check(2, &format!("{address}\n")), 1);
        assert_eq!(check(2, &format!("{address}\r\n")), 0);
        assert_eq!(check(2, &address.replace('a', "A")), 0);
        assert_eq!(check(2, &address[..70]), 0);
        assert_eq!(check(1, ""), 0);
        assert_eq!(check(3, ""), -1);
        assert_eq!(
            unsafe { trureturing_lean_field_v1(1, std::ptr::null(), 3) },
            -1
        );
    }
}
