//! Installed check-delta evaluates applicability immediately before each
//! body. An earlier error must prevent later predicates from running.
use super::{DeltaRuleContext, Result, utility};
use crate::source_entry::scoped::seeds::stem_kind;
use crate::{
    capacity_facts, gid,
    policy::{
        dispatch::{self, DeltaStep},
        duplicate, hearts_delta, judge_inputs, lean_closure,
    },
    source_entry::rules::PRIORITY,
    tower::yaml::{self, Value},
};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaRule {
    Imports = 1,
    Capacity = 3,
    Hearts = 8,
    Anchors = 17,
    Bootstrap = 22,
    Skeleton = 25,
    Duplicate = 28,
    Judge = 30,
    Utility = 31,
    Narrative = 32,
    ModuleState = 34,
}

impl DeltaRule {
    const ALL: [Self; 11] = [
        Self::Imports,
        Self::Capacity,
        Self::Hearts,
        Self::Anchors,
        Self::Bootstrap,
        Self::Skeleton,
        Self::Duplicate,
        Self::Judge,
        Self::Utility,
        Self::Narrative,
        Self::ModuleState,
    ];
}

fn wide(path: &str) -> Vec<u16> {
    path.encode_utf16().collect()
}

pub(super) fn managed(path: &str) -> bool {
    lean_closure::report_member(
        path == "Trureturing.lean",
        path.starts_with("D5/"),
        false,
        path.ends_with(".lean"),
    )
}

impl DeltaRuleContext<'_> {
    pub fn lean_producer_affected(&self) -> bool {
        self.delta.rule_inputs().any(|(path, _)| {
            dispatch::lean_producer(
                path == "lean-report-inputs.json",
                path.starts_with("tools/"),
                path.starts_with("tools/tests/"),
                self.registered.contains(path),
                path.starts_with(".github/workflows/"),
                matches!(
                    path,
                    "lean-toolchain" | "lakefile.toml" | "lakefile.lean" | "lake-manifest.json"
                ),
            )
        })
    }

    fn literature_affected(&self) -> Result<bool> {
        const QUERIES: &str = "Library/queries.yaml";
        let changes = self.delta.raw();
        if changes.contains_key(QUERIES) {
            return Ok(true);
        }
        if !self.current.files.contains_key(QUERIES) {
            return Ok(false);
        }
        // A malformed query document contributes no references here.
        let Ok(Value::Map(root)) = yaml::parse(self.current.text(QUERIES)?) else {
            return Ok(false);
        };
        let Some(Value::List(queries)) = root.get("queries") else {
            return Ok(false);
        };
        Ok(queries.iter().any(|query| {
            let Value::Map(fields) = query else { return false };
            matches!(fields.get("source_path"), Some(Value::Text(path)) if changes.contains_key(path))
                || matches!(fields.get("target_gid"), Some(Value::Text(gid)) if
                    gid::target_path(gid).is_some_and(|path| changes.contains_key(&path)))
        }))
    }

    fn affected(&self, rule: DeltaRule) -> Result<bool> {
        let changes = self.delta.raw();
        let names = || changes.keys().map(String::as_str);
        Ok(match rule {
            DeltaRule::Imports => {
                names().any(|p| p.ends_with(".lean") || p == "Reg/lakefile.toml")
                    || self.lean_producer_affected()
            }
            DeltaRule::Capacity => names().any(|p| !capacity_facts::structural_exclusion(p)),
            DeltaRule::Hearts => {
                let paths: Vec<_> = names().map(wide).collect();
                !hearts_delta::needs_producer(&paths.iter().map(Vec::as_slice).collect::<Vec<_>>())
                    || self.lean_producer_affected()
            }
            DeltaRule::Anchors => {
                self.literature_affected()? || names().any(managed) || self.lean_producer_affected()
            }
            DeltaRule::Bootstrap => self.delta.bootstrap_affected()?,
            DeltaRule::Skeleton => names().any(|p| stem_kind(p) != 0),
            DeltaRule::Duplicate => changes.iter().any(|(path, kind)| {
                duplicate::selected(
                    *kind == 3,
                    managed(path),
                    self.current.files.contains_key(path),
                )
            }),
            DeltaRule::Judge => names().any(|path| judge_inputs::any(&[&wide(path)])),
            DeltaRule::Utility => utility::affected(self)?,
            DeltaRule::Narrative => names().any(|p| stem_kind(p) == 2),
            DeltaRule::ModuleState => self.module_state_affected(),
        })
    }

    /// Drive the installed priority order, including skips for current-only
    /// rules. The caller records execution and evaluates selected bodies.
    pub fn visit_rules(
        &self,
        mut visit: impl FnMut(u8, Option<DeltaRule>) -> Result<()>,
    ) -> Result<()> {
        for &id in PRIORITY {
            let rule = DeltaRule::ALL.into_iter().find(|&rule| rule as u8 == id);
            let selected =
                match dispatch::delta_step(id, rule.is_some(), self.implementation_changed) {
                    DeltaStep::Skip => None,
                    DeltaStep::Execute => rule,
                    DeltaStep::Ask => {
                        let rule = rule.ok_or("invalid native delta phase")?;
                        self.affected(rule)?.then_some(rule)
                    }
                };
            visit(id, selected)?;
        }
        Ok(())
    }
}
