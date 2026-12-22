use crate::policy;
use serde::Deserialize;
use std::collections::BTreeSet;

/// # Safety
/// The caller supplies len pinned UTF-16 units for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_path_manifest_v1(data: *const u16, len: i32) -> u32 {
    if len == 0 {
        return policy::path_manifest(&[]);
    }
    if len < 0 || data.is_null() || !data.is_aligned() {
        return u32::MAX;
    }
    policy::path_manifest(unsafe { std::slice::from_raw_parts(data, len as usize) })
}

#[test]
fn manifest_checks_termination_before_empty_fields() {
    for (value, expected) in [
        ("", 0),
        ("a\0a\0", 0),
        ("\u{1f680}\0", 0),
        ("\n\0", 0),
        ("a", 1),
        ("\0a", 1),
        ("a\0\0b", 1),
        ("\0", 2),
        ("a\0\0", 2),
    ] {
        let units: Vec<_> = value.encode_utf16().collect();
        assert_eq!(
            unsafe { trureturing_path_manifest_v1(units.as_ptr(), units.len() as i32) },
            expected
        );
    }
    assert_eq!(
        unsafe { trureturing_path_manifest_v1(std::ptr::null(), 1) },
        u32::MAX
    );
    assert_eq!(
        unsafe { trureturing_path_manifest_v1(std::ptr::null(), 0) },
        0
    );
    assert_eq!(unsafe { trureturing_path_manifest_v1(&0, -1) }, u32::MAX);
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    requested: BTreeSet<String>,
    observed: BTreeSet<String>,
    repeated: Vec<[String; 3]>,
}

fn names(set: &BTreeSet<String>) -> Vec<Vec<u8>> {
    set.iter().map(|s| s.as_bytes().to_vec()).collect()
}

impl Request {
    pub fn check(&self) -> crate::Result<()> {
        for [path, first, next] in &self.repeated {
            if !policy::report_bytes_equal(first.as_bytes(), next.as_bytes()) {
                return Err(format!("scoped reports disagree on {path}").into());
            }
        }
        if !policy::report_roots_equal(&names(&self.requested), &names(&self.observed)) {
            let unexpected = self
                .observed
                .difference(&self.requested)
                .collect::<Vec<_>>();
            if !unexpected.is_empty() {
                return Err("unexpected roots in scoped Lean report".into());
            }
            let mut missing: Vec<_> = self.requested.difference(&self.observed).cloned().collect();
            missing.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            return Err(format!(
                "scoped Lean report is missing roots: {}",
                missing.join(", ")
            )
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_roots_and_modules_must_agree() {
        let mut request: Request = serde_json::from_str(
            r#"{"requested":["B","A"],"observed":["A","B","A"],"repeated":[["D.lean","abc","abc"]]}"#,
        )
        .unwrap();
        request.check().unwrap();
        request.repeated[0][2] = "abd".to_string();
        assert_eq!(
            request.check().unwrap_err().to_string(),
            "scoped reports disagree on D.lean"
        );
        request.repeated[0][2] = "ab".to_string();
        assert!(request.check().is_err());
    }

    #[test]
    fn exact_union_including_empty_and_same_size_replacement() {
        let mut request: Request =
            serde_json::from_str(r#"{"requested":[],"observed":[],"repeated":[]}"#).unwrap();
        request.check().unwrap();
        request.requested.insert("A".into());
        assert_eq!(
            request.check().unwrap_err().to_string(),
            "scoped Lean report is missing roots: A"
        );
        request.observed.insert("B".into());
        assert!(request.check().is_err());
        request.observed.insert("A".into());
        assert!(request.check().is_err());
    }
}
