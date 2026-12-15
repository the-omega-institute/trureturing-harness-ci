use crate::policy;
use serde::Deserialize;
use std::collections::BTreeSet;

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
