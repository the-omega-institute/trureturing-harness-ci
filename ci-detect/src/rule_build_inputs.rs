use crate::policy::first_missing_input;
use serde::Deserialize;
use std::collections::HashSet;

const MANIFEST: &str = "Meta/engineering-projects.json";

/// The caller validates the engineering manifest and enumerates files in the same snapshot.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleBuildInputs {
    inputs: Vec<String>,
    paths: HashSet<String>,
}

impl RuleBuildInputs {
    pub fn select(self) -> Result<Vec<String>, String> {
        if !self.paths.contains(MANIFEST) {
            return Err(format!(
                "missing engineering project registration: {MANIFEST}"
            ));
        }
        let present: Vec<bool> = self
            .inputs
            .iter()
            .map(|path| self.paths.contains(path))
            .collect();
        if let Some(index) = first_missing_input(&present) {
            return Err(format!(
                "registered rule build input is absent: {} (registration {MANIFEST})",
                self.inputs[index]
            ));
        }
        let mut selected = self.inputs;
        if !selected.iter().any(|input| input == MANIFEST) {
            selected.push(MANIFEST.to_owned());
        }
        Ok(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::{MANIFEST, RuleBuildInputs};

    fn select(inputs: &[&str], paths: &[&str]) -> Result<Vec<String>, String> {
        RuleBuildInputs {
            inputs: inputs.iter().map(|path| (*path).to_owned()).collect(),
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        }
        .select()
    }

    #[test]
    fn uses_the_declared_order_and_the_exact_snapshot() {
        assert_eq!(
            select(&["A", "b"], &[MANIFEST, "A", "b", "c"]),
            Ok(vec!["A".into(), "b".into(), MANIFEST.into()])
        );
        assert_eq!(select(&[MANIFEST], &[MANIFEST]), Ok(vec![MANIFEST.into()]));
        assert_eq!(select(&[], &[MANIFEST]), Ok(vec![MANIFEST.into()]));
        assert_eq!(
            select(&["A", "b", "c"], &[MANIFEST, "a"]),
            Err(format!(
                "registered rule build input is absent: A (registration {MANIFEST})"
            ))
        );
        assert_eq!(
            select(&["A", "b", "c"], &[MANIFEST, "A", "c"]),
            Err(format!(
                "registered rule build input is absent: b (registration {MANIFEST})"
            ))
        );
        assert_eq!(
            select(&["A"], &[]),
            Err(format!(
                "missing engineering project registration: {MANIFEST}"
            ))
        );
    }
}
