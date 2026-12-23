//! First part of PullRequestLeanChecks.CreatePlan, before import discovery.
//! Only propagation drops unchanged Inspector modules. Scribe and projection
//! still see the original change list, including paths that disappeared.
use super::{Inputs, Output, Result};
use crate::{
    gid::semantic_path,
    policy::{
        self,
        lean_plan::{self, Frozen, Source},
    },
};
use indexmap::IndexSet;

const INTERNAL: &str = "src/";
const INSPECTOR: &str = "tools/lean-inspector/";
const INTERFACE: &str = "tools/lean-inspector-interface/";

#[derive(Debug, Default)]
pub struct Seeds {
    pub changed: IndexSet<String>,
    pub targets: IndexSet<String>,
    pub scribe_paths: IndexSet<String>,
    pub include_internal: bool,
}

pub(super) fn module(path: &str) -> Option<(Source, String)> {
    let lean = path.ends_with(".lean");
    let report = policy::lean_closure::report_member(
        path == "Trureturing.lean",
        path.starts_with("D5/"),
        path.starts_with("Reg/"),
        lean,
    );
    let source = lean_plan::source(
        report,
        lean,
        path.ends_with("/lakefile.lean"),
        path.starts_with(INTERNAL),
        path.starts_with(INSPECTOR),
        path.starts_with(INTERFACE),
    );
    let stem = path.strip_suffix(".lean")?;
    let name = match source {
        Source::Other => return None,
        Source::Report => stem,
        Source::Internal => stem.strip_prefix(INTERNAL)?,
        Source::Inspector => stem.strip_prefix(INSPECTOR)?,
        Source::Interface => stem.strip_prefix(INTERFACE)?,
    };
    Some((source, name.replace('/', ".")))
}

pub(super) fn stem_kind(path: &str) -> u8 {
    policy::blueprint::stem_kind(
        &path.encode_utf16().collect::<Vec<_>>(),
        &b"Blueprint/".map(u16::from),
        &b".md".map(u16::from),
        &b".scribe.cs".map(u16::from),
    )
}

impl Inputs {
    fn scribe_paths(&self) -> Result<IndexSet<String>> {
        let mut result: IndexSet<_> = self.paths.iter().cloned().collect();
        for path in &self.paths {
            let kind = stem_kind(path);
            let stem = match kind {
                1 => &path[..path.len() - ".md".len()],
                2 => &path[..path.len() - ".scribe.cs".len()],
                _ => continue,
            };
            let markdown = format!("{stem}.md");
            let source = format!("{stem}.scribe.cs");
            if self.current.files.contains_key(&markdown)
                && !self.current.files.contains_key(&source)
            {
                return Err(format!(
                    "Blueprint markdown has no matching .scribe.cs source: {markdown}"
                ));
            }
            result.insert(source);
        }
        Ok(result)
    }

    fn frozen_seed(
        &self,
        path: &str,
        seeds: &mut Seeds,
        annotation_only: &mut impl FnMut(&str, &[u8], &[u8]) -> Result<bool>,
    ) -> Result<()> {
        let owner = semantic_path::frozen_owner(path)
            .filter(|p| self.current.files.contains_key(*p))
            .and_then(module);
        let current = self.current.files.get(path);
        let old = self.baseline.as_ref().and_then(|s| s.files.get(path));
        let bodies = old
            .and_then(|f| f.body.as_deref())
            .zip(current.and_then(|f| f.body.as_deref()));
        let step = lean_plan::frozen(
            owner.is_some(),
            current.is_some(),
            matches!(owner, Some((Source::Report, _))),
            bodies.is_some(),
        );
        match step {
            Frozen::Skip => return Ok(()),
            Frozen::Invalid => return Err(format!("invalid frozen state owner: {path}")),
            Frozen::Inspect | Frozen::Propagate => {}
        }
        let (_, name) = owner.ok_or("missing frozen seed owner")?;
        if step == Frozen::Inspect
            && let Some((before, after)) = bodies
            && lean_plan::annotation_candidate(before, after)
            && annotation_only(path, before, after)?
        {
            seeds.targets.insert(name);
        } else {
            seeds.changed.insert(name);
        }
        Ok(())
    }

    /// Classify changed paths before module and import discovery.
    pub fn plan_seeds(&self) -> std::result::Result<Seeds, Output> {
        self.seeds(crate::source_entry::frozen_record::annotation_only)
    }

    /// The record reader must validate the older bytes first. Never enter
    /// it without two distinct, observed bodies and a surviving report owner.
    fn seeds(
        &self,
        mut annotation_only: impl FnMut(&str, &[u8], &[u8]) -> Result<bool>,
    ) -> std::result::Result<Seeds, Output> {
        let mut seeds = Seeds {
            scribe_paths: self.scribe_paths().map_err(|e| self.failure(e))?,
            ..Seeds::default()
        };
        for path in &self.paths {
            if let Some((kind, name)) = module(path) {
                seeds.include_internal |= kind == Source::Internal;
                if !self.unchanged_inspector.contains_key(path) {
                    seeds.changed.insert(name);
                }
            }
        }
        for path in &self.paths {
            if policy::hearts_delta::under_frozen_root(&path.encode_utf16().collect::<Vec<_>>()) {
                self.frozen_seed(path, &mut seeds, &mut annotation_only)
                    .map_err(|e| self.failure(e))?;
            }
            if path.starts_with("D5/") && path.ends_with(".lean") {
                let mirror = format!("Reg/{path}");
                if self.current.files.contains_key(&mirror)
                    && let Some((_, name)) = module(&mirror)
                {
                    seeds.targets.insert(name);
                }
            }
        }
        Ok(seeds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_entry::snapshot::{Entry, Snapshot};

    fn inputs(paths: &[&str]) -> Inputs {
        Inputs {
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            ..Default::default()
        }
    }
    fn add(s: &mut Snapshot, path: &str, bytes: Option<&[u8]>) {
        s.files.insert(
            path.to_owned(),
            Entry {
                mode: "100644",
                body: bytes.map(Into::into),
                identity: None,
            },
        );
    }
    fn never(_: &str, _: &[u8], _: &[u8]) -> Result<bool> {
        panic!("unexpected record read")
    }
    fn read(i: &Inputs) -> Seeds {
        i.seeds(never).unwrap_or_else(|o| panic!("{}", o.stderr))
    }

    #[test]
    fn report_roots_are_kept_and_program_roots_are_stripped() {
        use Source::*;
        for (path, kind, name) in [
            ("Trureturing.lean", Report, "Trureturing"),
            ("D5/S0/Owner.lean", Report, "D5.S0.Owner"),
            ("Reg/D5/S0/Owner.lean", Report, "Reg.D5.S0.Owner"),
            ("Reg/lakefile.lean", Report, "Reg.lakefile"),
            ("tools/lean-inspector/Lib/F.lean", Inspector, "Lib.F"),
            ("tools/lean-inspector-interface/A.lean", Interface, "A"),
            ("src/Foo/Bar.lean", Internal, "Foo.Bar"),
        ] {
            assert_eq!(module(path), Some((kind, name.into())));
        }
        for path in [
            "tools/lean-inspector/lakefile.lean",
            "src/Dir/lakefile.lean",
            "D5/No.LEAN",
            "Trureturing/A.lean",
            "tools/lean-inspector-other/A.lean",
        ] {
            assert!(module(path).is_none());
        }
    }

    #[test]
    fn pairing_precedes_all_owner_errors_and_keeps_changed_order() {
        let invalid = "Golden/Frozen/state/d5/A.lean.json";
        let mut i = inputs(&[invalid, "Blueprint/B.scribe.cs", "Blueprint/A.md"]);
        for p in [invalid, "Blueprint/A.md", "Blueprint/B.md"] {
            add(&mut i.current, p, None);
        }
        let err = |i: &Inputs| i.seeds(never).unwrap_err().stderr;
        assert_eq!(
            err(&i),
            "INFRASTRUCTURE_FAILURE Blueprint markdown has no matching .scribe.cs source: Blueprint/B.md\n"
        );
        i.paths.reverse();
        assert!(err(&i).ends_with("Blueprint/A.md\n"));
        i.current.files.clear();
        let plan = read(&i);
        assert_eq!(
            plan.scribe_paths.into_iter().collect::<Vec<_>>(),
            [
                "Blueprint/A.md",
                "Blueprint/B.scribe.cs",
                invalid,
                "Blueprint/A.scribe.cs"
            ]
        );
    }

    #[test]
    fn removed_modules_propagate_and_mirrors_are_only_direct_targets() {
        let inspector = "tools/lean-inspector/Stable.lean";
        let mut i = inputs(&[
            "D5/Removed.lean",
            inspector,
            "src/A.lean",
            "src/lakefile.lean",
        ]);
        add(&mut i.current, "Reg/D5/Removed.lean", None);
        i.unchanged_inspector
            .insert(inspector.into(), b"source".as_slice().into());
        let s = read(&i);
        assert!(s.include_internal && s.scribe_paths.contains(inspector));
        assert_eq!(
            s.changed.into_iter().collect::<Vec<_>>(),
            ["D5.Removed", "A"]
        );
        assert_eq!(
            s.targets.into_iter().collect::<Vec<_>>(),
            ["Reg.D5.Removed"]
        );
        assert!(!read(&inputs(&["src/lakefile.lean"])).include_internal);
    }

    const RECORD: &str = "Golden/Frozen/state/D5/A_B/C_2.lean.json";
    const OWNER: &str = "D5/A_B/C_2.lean";
    #[test]
    fn annotation_requires_distinct_read_bodies_and_does_not_remove_a_source_change() {
        let mut i = inputs(&[RECORD]);
        add(&mut i.current, OWNER, None);
        add(&mut i.current, RECORD, Some(b"new"));
        assert!(read(&i).changed.contains("D5.A_B.C_2"));
        for bytes in [None, Some(b"new".as_slice())] {
            add(i.baseline.get_or_insert_default(), RECORD, bytes);
            assert!(read(&i).changed.contains("D5.A_B.C_2"));
        }
        add(i.baseline.get_or_insert_default(), RECORD, Some(b"old"));
        for same in [false, true] {
            let mut calls = 0;
            let s = i
                .seeds(|p, b, a| {
                    calls += 1;
                    assert_eq!((p, b, a), (RECORD, b"old".as_slice(), b"new".as_slice()));
                    Ok(same)
                })
                .unwrap_or_else(|o| panic!("{}", o.stderr));
            assert_eq!(calls, 1);
            assert_eq!(s.targets.contains("D5.A_B.C_2"), same);
            assert_eq!(s.changed.contains("D5.A_B.C_2"), !same);
        }
        i.paths.push(OWNER.into());
        for _ in 0..2 {
            let s = i
                .seeds(|_, _, _| Ok(true))
                .unwrap_or_else(|o| panic!("{}", o.stderr));
            assert!(s.targets.contains("D5.A_B.C_2") && s.changed.contains("D5.A_B.C_2"));
            i.paths.reverse();
        }
        assert_eq!(
            i.seeds(|_, _, _| Err("bad record".into()))
                .unwrap_err()
                .stderr,
            "INFRASTRUCTURE_FAILURE bad record\n"
        );
    }

    #[test]
    fn invalid_and_deleted_owners_are_distinct() {
        for path in [
            RECORD,
            "Golden/Frozen/state/D5/_A.lean.json",
            "Golden/Frozen/state/D5/a.lean.json",
            "Golden/Frozen/state/D5/A-X.lean.json",
            "Golden/Frozen/state/D5/A.B.lean.json",
            "Golden/Frozen/state/D5/1A.lean.json",
        ] {
            let mut i = inputs(&[path]);
            add(&mut i.current, path, Some(b"state"));
            if path != RECORD {
                add(&mut i.current, &path[20..path.len() - 5], None);
            }
            assert_eq!(
                i.seeds(never).unwrap_err().stderr,
                format!("INFRASTRUCTURE_FAILURE invalid frozen state owner: {path}\n")
            );
            i.current.files.clear();
            assert!(read(&i).changed.is_empty());
        }
    }
}
