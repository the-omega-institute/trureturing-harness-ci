//! Delta bootstrap uses the protected comparison, including copy sources.
//! The supplied manifest and the Lean plan have already discarded those paths.
use super::{Result, git::PIN};
use crate::{
    git_release::Changes,
    policy::bootstrap::{self, ChangedPaths, Selection},
};

#[cfg(test)]
mod tests;

const INVALID: &str = "invalid native bootstrap selection";
const MESSAGE: &str = "protected-surface change detected (SL-022)";

// BootstrapProtectionPolicy in registration order. The Boolean is
// OrdinalIgnoreCase. All three case-insensitive patterns are ASCII.
const EXACT: u32 = 0;
const PREFIX: u32 = 1;
const SUFFIX: u32 = 2;
const CONTAINS: u32 = 3;
const MATCHERS: &[(&str, u32, bool)] = &[
    ("tools/", PREFIX, false),
    ("Meta/FILEMAP.toml", EXACT, false),
    ("Meta/domains.yaml", EXACT, false),
    ("/Hearts.lean", SUFFIX, false),
    ("/X_Assumptions/", CONTAINS, false),
    ("Meta/golden/", PREFIX, true),
    ("/Golden/", CONTAINS, true),
    (".sln", SUFFIX, false),
    (".slnx", SUFFIX, false),
    (".csproj", SUFFIX, false),
    (".scribe.cs", SUFFIX, false),
    ("Makefile", EXACT, false),
    ("global.json", EXACT, false),
    ("Directory.Build.", PREFIX, false),
    ("Directory.Packages.", PREFIX, false),
    ("packages.lock.json", SUFFIX, false),
    ("NuGet.Config", SUFFIX, true),
    ("lean-toolchain", EXACT, false),
    ("lakefile.toml", EXACT, false),
    ("lake-manifest.json", EXACT, false),
    (".github/CODEOWNERS", EXACT, false),
    (".github/workflows/", PREFIX, false),
    (".github/scripts/", PREFIX, false),
];

struct Paths<'a, 'b> {
    raw: &'b [&'a str],
    atoms: Vec<(Vec<u16>, u32, bool)>,
    selected: Vec<&'a str>,
}

impl ChangedPaths for Paths<'_, '_> {
    fn protected(&mut self, index: i32) -> i32 {
        let path: Vec<_> = self.raw[index as usize].encode_utf16().collect();
        i32::from(bootstrap::registered(&path, &self.atoms))
    }
    fn emit(&mut self, index: i32) -> i32 {
        self.selected.push(self.raw[index as usize]);
        1
    }
}

fn select<'a>(mode: Selection, raw: &[&'a str]) -> Result<(bool, Vec<&'a str>)> {
    let count = raw.len().try_into().map_err(|_| INVALID)?;
    let mut paths = Paths {
        raw,
        atoms: MATCHERS
            .iter()
            .map(|&(s, kind, ignore)| (s.encode_utf16().collect(), kind, ignore))
            .collect(),
        selected: vec![],
    };
    match bootstrap::select(mode, count, &mut paths) {
        0 => Ok((false, vec![])),
        1 => Ok((true, paths.selected)),
        _ => Err(INVALID.into()),
    }
}

pub(super) fn is_protected(path: &str) -> Result<bool> {
    Ok(select(Selection::Any, &[path])?.0)
}

fn paths(changes: &Changes) -> Vec<&str> {
    changes.keys().map(String::as_str).collect()
}

pub(super) enum Profile {
    Clear,
    Protected(Vec<String>),
}

impl Profile {
    pub(super) fn evaluate(changes: &Changes) -> Result<Self> {
        let (required, selected) = select(Selection::Collect, &paths(changes))?;
        if !required {
            return Ok(Self::Clear);
        }
        if !select(Selection::AllProtected, &selected)?.0 {
            return Err("Protected-surface evaluation requires a non-empty protected change set. (Parameter 'changeSet')".into());
        }
        Ok(Self::Protected(
            selected.into_iter().map(str::to_owned).collect(),
        ))
    }

    pub(super) fn view<'a>(&'a self, changes: &'a Changes) -> Delta<'a> {
        Delta {
            changes,
            profile: self,
        }
    }
}

/// The rule pass gets two views of one validated, release-expanded comparison.
pub struct Delta<'a> {
    changes: &'a Changes,
    profile: &'a Profile,
}

impl<'a> Delta<'a> {
    pub fn raw(&self) -> &'a Changes {
        self.changes
    }

    pub fn rule_inputs(&self) -> impl Iterator<Item = (&'a str, u8)> {
        self.changes
            .iter()
            .filter(|(path, _)| path.as_str() != PIN)
            .map(|(path, &kind)| (path.as_str(), kind))
    }

    pub fn protected(&self) -> Option<&'a [String]> {
        match self.profile {
            Profile::Clear => None,
            Profile::Protected(paths) => Some(paths),
        }
    }

    /// SL-022 is also eligible on implementation changes. Keep the affected
    /// predicate separate from the rule evaluation and the final gate decision.
    pub fn bootstrap_affected(&self) -> Result<bool> {
        Ok(select(Selection::Any, &paths(self.changes))?.0)
    }

    pub fn bootstrap_findings(&self) -> Result<Vec<(&'a str, &'static str)>> {
        let (_, selected) = select(Selection::Collect, &paths(self.changes))?;
        Ok(selected.into_iter().map(|path| (path, MESSAGE)).collect())
    }
}
