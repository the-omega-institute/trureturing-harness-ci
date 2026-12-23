use super::{camel, describe, parse};
use crate::policy::reg;

pub(super) fn classify(path: &str) -> u32 {
    let stem = path.strip_suffix(".lean");
    let auxiliary = stem.and_then(|value| {
        value
            .strip_prefix("Reg/Support/")
            .or_else(|| value.strip_prefix("Reg/Catalogs/"))
    });
    // The original module regex accepts one terminal LF per segment.
    let segments: Vec<_> = auxiliary
        .into_iter()
        .flat_map(|s| s.split('/'))
        .map(|s| camel(s.strip_suffix('\n').unwrap_or(s)))
        .collect();
    let owner = path.strip_prefix("Reg/").filter(|s| s.starts_with("D5/"));
    let formal = owner.is_some_and(|suffix| {
        let Some(gid) = describe(suffix).and_then(|d| d.gid) else {
            return false;
        };
        parse(&gid).is_some_and(|address| {
            address.plane == "F"
                && address.selector.is_none()
                && format!("D5/{}", address.coordinates.join("/")) == gid
                && address.path == suffix
        })
    });
    reg::classify(
        stem.is_some(),
        auxiliary.is_some(),
        &segments,
        formal,
        owner.is_some_and(|s| s.starts_with("D5/X_")),
    )
}

/// # Safety
/// The caller pins len readable UTF-16 code units for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_reg_path_v1(data: *const u16, len: i32) -> u32 {
    if data.is_null() || !data.is_aligned() || len < 0 {
        return u32::MAX;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| classify(&String::from_utf16_lossy(units))).unwrap_or(u32::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_reg_step_v1(kind: u32, owner: u32, domain: u32) -> u32 {
    if kind > 3 || owner > 2 || domain > 2 {
        return u32::MAX;
    }
    reg::step(kind, owner, domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(path: &str) -> u32 {
        let units: Vec<_> = path.encode_utf16().collect();
        unsafe { trureturing_reg_path_v1(units.as_ptr(), units.len() as i32) }
    }

    #[test]
    fn auxiliary_segments_and_owner_round_trips() {
        for (path, kind) in [
            ("Reg/Support/A.lean", 1),
            ("Reg/Catalogs/Family/A2.lean", 1),
            ("Reg/Support/A\n/B\n.lean", 1),
            ("Reg/Support/A\r\n.lean", 0),
            ("Reg/Support/A.lean\n", 0),
            ("Reg/Support/.lean", 0),
            ("Reg/Catalogs/a/B.lean", 0),
            ("Reg/Catalogs/A/B_C.lean", 0),
            ("Reg/D5/X_Assumptions/Ring.lean", 2),
            ("Reg/D5/X_Unknown/Ring.lean", 0),
            ("Reg/D5/S0/Unknown/Ring.lean", 3),
            ("Reg/D5/S0/Carrier/Ring.name.lean", 0),
            ("Reg/D5/S0/Carrier/Carrier/X.lean", 0),
            ("Reg/D9/S0/Carrier/X.lean", 0),
            ("Reg/lakefile.toml", 0),
            ("Reg/lake-manifest.json", 0),
        ] {
            assert_eq!(call(path), kind, "{path:?}");
        }
        assert_eq!(
            unsafe { trureturing_reg_path_v1(std::ptr::null(), 0) },
            u32::MAX
        );
    }

    #[test]
    fn validate_owner_before_requesting_a_domain() {
        let step = trureturing_reg_step_v1;
        for kind in 2..=3 {
            assert_eq!(step(kind, 0, 0), 2);
            assert_eq!(step(kind, 1, 0), 0);
        }
        assert_eq!(step(2, 2, 0), 1);
        assert_eq!(step(3, 2, 0), 3);
        assert_eq!(step(3, 2, 1), 0);
        assert_eq!(step(3, 2, 2), 1);
        assert_eq!(step(4, 0, 0), u32::MAX);
        assert_eq!(step(3, 3, 0), u32::MAX);
    }
}
