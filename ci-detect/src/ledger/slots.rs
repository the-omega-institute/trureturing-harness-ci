use crate::finding_order::valid_span;
use crate::policy::address::{self, Key, Slot};
use crate::policy::bootstrap::matches;

pub(super) const SLOTS: [Slot; 15] = {
    use Slot::*;
    [
        None,
        Entry,
        CoverageList,
        CoverageEntry,
        CoverageGid,
        Receipts,
        ReceiptList,
        ReceiptEntry,
        ReceiptGid,
        Workflow,
        WorkflowJobs,
        WorkflowJob,
        WorkflowSteps,
        WorkflowStep,
        WorkflowStepScalar,
    ]
};

pub(crate) fn key(name: &[u16]) -> Key {
    let is = |pattern: &[u16]| matches(name, pattern, 0, false);
    if is(&b"coverage_gids".map(u16::from)) {
        Key::Coverage
    } else if is(&b"receipts".map(u16::from)) {
        Key::Receipts
    } else if is(&b"scribe".map(u16::from)) {
        Key::Scribe
    } else if is(&b"gid".map(u16::from)) {
        Key::Gid
    } else if is(&b"jobs".map(u16::from)) {
        Key::Jobs
    } else if is(&b"steps".map(u16::from)) {
        Key::Steps
    } else if is(&b"if".map(u16::from)) || is(&b"name".map(u16::from)) {
        Key::Label
    } else {
        Key::Other
    }
}

/// # Safety
/// The caller pins the UTF-16 path or property name for this call.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_ledger_slot_v1(
    edge: i32,
    parent: i32,
    text: *const u16,
    len: i32,
    kind: i32,
) -> i32 {
    let Some(&parent) = SLOTS.get(parent as usize) else {
        return -1;
    };
    if len < 0 || !valid_span(text, len as usize) || !(0..=7).contains(&kind) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: the checked span is borrowed only until the call returns.
        let units = unsafe { std::slice::from_raw_parts(text, len as usize) };
        let next = match edge {
            0 => address::yaml_root(
                units,
                &b"tools/ci/workflows/".map(u16::from),
                &b".github/workflows/".map(u16::from),
            ),
            1 => address::property(parent, key(units), kind),
            2 => address::element(parent, kind),
            _ => return -1,
        };
        next as i32
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance(edge: i32, parent: i32, text: &str, kind: i32) -> i32 {
        let units: Vec<_> = text.encode_utf16().collect();
        // SAFETY: units remain live throughout the call.
        unsafe {
            trureturing_ledger_slot_v1(edge, parent, units.as_ptr(), units.len() as i32, kind)
        }
    }

    #[test]
    fn only_direct_yaml_paths_start_workflows() {
        for prefix in ["tools/ci/workflows/", ".github/workflows/"] {
            for suffix in ["", "check.yml", "检查.yml", "a\0b"] {
                assert_eq!(advance(0, 0, &format!("{prefix}{suffix}"), 0), 9);
            }
            for path in [
                format!("{prefix}a/b.yml"),
                prefix.to_uppercase(),
                format!("/{prefix}"),
            ] {
                assert_eq!(advance(0, 0, &path, 0), 1);
            }
        }
    }

    #[test]
    fn transitions_preserve_the_scanner_ordinals_and_types() {
        for parent in 0..15 {
            for kind in 0..=7 {
                for name in [
                    "coverage_gids",
                    "receipts",
                    "scribe",
                    "gid",
                    "jobs",
                    "steps",
                    "if",
                    "name",
                    "Name",
                    "name\0",
                    "",
                    "编辑",
                ] {
                    let expected = match (parent, name, kind) {
                        (1, "coverage_gids", _) => 2,
                        (1, "receipts", _) => 5,
                        (5, "scribe", _) => 6,
                        (3, "gid", _) => 4,
                        (7, "gid", _) => 8,
                        (9, "jobs", 1) => 10,
                        (10, _, 1) => 11,
                        (11, "steps", 2) => 12,
                        (13, "if" | "name", 3) => 14,
                        _ => 0,
                    };
                    assert_eq!(advance(1, parent, name, kind), expected);
                }
                let expected = match (parent, kind) {
                    (2, 1) => 3,
                    (6, _) => 7,
                    (12, 1) => 13,
                    _ => 0,
                };
                assert_eq!(advance(2, parent, "", kind), expected);
            }
        }
    }

    #[test]
    fn bad_frame_does_not_leak_into_the_next_transition() {
        // SAFETY: a null pointer must be rejected before forming the slice.
        assert_eq!(
            unsafe { trureturing_ledger_slot_v1(1, 13, std::ptr::null(), 4, 3) },
            -1
        );
        for (edge, parent, kind) in [(3, 13, 3), (1, -1, 3), (2, 15, 1), (1, 13, 8)] {
            assert_eq!(advance(edge, parent, "name", kind), -1);
        }
        assert_eq!(advance(1, 13, "name", 3), 14);
    }
}
