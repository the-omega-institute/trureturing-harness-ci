//! Read the roots from the captured provenance stream before loading the
//! report. The issuer consumes the remaining properties only after Verify.
use super::{Bundle, INVALID, Result, policy, report_agreement};
use crate::source_entry::materials;

// JsonDocument.Parse(Stream) accepts one leading UTF-8 BOM.
pub(super) fn stream(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
}

impl Bundle<'_> {
    pub(super) fn roots(&self, provenance: &[u8]) -> Result<Vec<String>> {
        let mut token = stream(provenance);
        for key in ["inputs", "scope", "roots"] {
            token = materials::document_property(token, key)?;
        }
        let mut roots = Vec::new();
        for item in materials::document_array(token)? {
            roots.push(materials::document_string(item)?.ok_or("null root in scoped Lean report")?);
        }
        // Validate the entire array first. A later null or invalid element
        // takes precedence over a root outside the request.
        let names: Vec<_> = self.requested.iter().chain(&roots).map(Some).collect();
        let first = report_agreement::ordinal_indices(names.into_iter()).ok_or(INVALID)?;
        if !policy::scoped_roots_allowed(&first, self.requested.len()) {
            return Err(format!(
                "unexpected roots in scoped Lean report {}",
                self.path.display()
            ));
        }
        Ok(roots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn parse(body: &[u8]) -> Result<Vec<String>> {
        Bundle {
            path: Path::new("/original/report.json"),
            workspace: Path::new("/workspace"),
            requested: &["A".into(), "B".into()].into(),
            supplemental: &Default::default(),
        }
        .roots(body)
    }

    #[test]
    fn allowed_roots_keep_order_and_multiplicity() {
        assert_eq!(
            parse(b"\xef\xbb\xbf{\"inputs\":0,\"inputs\":{\"scope\":{\"roots\":[\"B\",\"A\",\"B\"]}}}").unwrap(),
            ["B","A","B"]
        );
        for value in [r#"[]"#, r#"["a"]"#, r#"["A","C"]"#] {
            let s = format!(r#"{{"inputs":{{"scope":{{"roots":{value}}}}}}}"#);
            assert_eq!(
                parse(s.as_bytes()).unwrap_err(),
                "unexpected roots in scoped Lean report /original/report.json"
            );
        }
    }

    #[test]
    fn syntax_precedes_selection_then_element_errors_precede_membership() {
        assert_eq!(
            parse(br#"{ "inputs": {"scope": {}} }"#).unwrap_err(),
            "The given key was not present in the dictionary."
        );
        assert!(
            parse(br#"{"inputs":{"scope":{"roots":["A"]}}}x"#)
                .unwrap_err()
                .starts_with("'x' is invalid after")
        );
        assert_eq!(
            parse(br#"{"inputs":{"scope":{"roots":["C",null]}}}"#).unwrap_err(),
            "null root in scoped Lean report"
        );
        assert_eq!(
            parse(br#"{"inputs":{"scope":{"roots":3}}}"#).unwrap_err(),
            materials::element_type("Array", b"3")
        );
        assert_eq!(
            parse(br#"{"inputs":{"scope":{"roots":[false]}}}"#).unwrap_err(),
            materials::element_type("String", b"false")
        );
    }

    #[test]
    fn only_accessed_strings_are_transcoded() {
        assert_eq!(
            parse(b"{\"inputs\":{\"scope\":{\"roots\":[\"\\u0041\"]}},\"extra\":\"\xff\"}")
                .unwrap(),
            ["A"]
        );
        assert_eq!(
            parse(b"{\"inputs\":{\"scope\":{\"roots\":[\"\xff\"]}}}").unwrap_err(),
            "Cannot transcode invalid UTF-8 JSON text to UTF-16 string."
        );
    }
}
