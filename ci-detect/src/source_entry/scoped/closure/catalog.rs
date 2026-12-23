//! Default check-current / check-delta catalog.
//! DeltaRuleContext owns every delta applicability decision.
use super::{DeltaRule, DeltaRuleContext, Output, Result};
use crate::source_entry::scoped::{DescribeLatexRecord, describe_latex};
use crate::{
    policy::{dispatch, finding, source_catalog},
    source_entry::{render, rules::PRIORITY},
};
use std::{cmp::Ordering, io::Write, time::Duration};

mod stage;
#[cfg(test)]
mod tests;
mod timing;
use render::{Deferred, Diagnostic, Stage as Completed};
pub use stage::Canonical;
use timing::Timing;

const OBSERVE: i32 = 0;
const BLOCK: i32 = 1;
const HUMAN: i32 = 2;

#[derive(Clone, Copy)]
enum Life {
    Active { current: bool },
    Deferred(Option<&'static str>),
}

#[derive(Clone, Copy)]
struct Descriptor {
    id: u8,
    title: &'static str,
    effect: i32,
    life: Life,
}

const fn active(id: u8, title: &'static str, effect: i32, current: bool) -> Descriptor {
    Descriptor {
        id,
        title,
        effect,
        life: Life::Active { current },
    }
}
const fn deferred(id: u8, title: &'static str, effect: i32, case: &'static str) -> Descriptor {
    Descriptor {
        id,
        title,
        effect,
        life: Life::Deferred(Some(case)),
    }
}

// RepositoryRules.CreateRegistrations, only the fields consumed by this stage.
// The current flag records the presence of a delegate, never its applicability.
const DEFAULT: &[Descriptor] = &[
    active(1, "Stratum import closure", BLOCK, true),
    active(2, "Sorry closure", BLOCK, true),
    active(3, "Capacity pressure", BLOCK, true),
    active(4, "Mirror completeness", BLOCK, true),
    active(6, "Generated status", BLOCK, true),
    deferred(7, "Conflict-of-interest gate", HUMAN, "D5-T0011"),
    active(8, "Frozen Hearts semantics", BLOCK, true),
    deferred(9, "Provenance gate", HUMAN, "D5-T0012"),
    active(10, "Generality closure", BLOCK, true),
    active(11, "Controlled domains", BLOCK, true),
    active(12, "Canonical Lean header", BLOCK, true),
    deferred(13, "Permanent task ledger", BLOCK, "D5-T0013"),
    deferred(14, "Toolchain upgrade compatibility", BLOCK, "D5-T0010"),
    active(15, "Machine field and GID grammar", BLOCK, true),
    active(17, "Typed anchor membership", BLOCK, false),
    active(19, "Balanced anomaly ledger", BLOCK, true),
    active(20, "Lean axiom closure", BLOCK, true),
    active(21, "Instantiated coordinate gate", BLOCK, true),
    active(22, "Meta bootstrap gate", HUMAN, false),
    active(23, "Describe LaTeX statement", OBSERVE, true),
    active(25, "Blueprint source-projection skeleton", BLOCK, true),
    active(26, "Scribe legacy constructor budget", BLOCK, true),
    active(28, "Duplicate statement advisory", OBSERVE, false),
    active(30, "Judge surface reads no other revision", BLOCK, false),
    active(31, "Computational utility admission", BLOCK, false),
    active(32, "Scribe narrative provenance", BLOCK, false),
    active(
        34,
        "Closed Lean modules missing frozen state",
        OBSERVE,
        false,
    ),
];

fn id(n: u8) -> String {
    format!("SL-{n:03}")
}

fn exact(mut expected: Vec<u8>, mut supplied: Vec<u8>) -> bool {
    expected.sort_unstable();
    supplied.sort_unstable();
    dispatch::exact(&expected, &supplied)
}

fn validate(descriptors: &[Descriptor], order: &[u8]) -> Result<Vec<Deferred>> {
    let expected: Vec<_> = (1..=23)
        .filter(|i| !matches!(i, 5 | 16 | 18))
        .chain([25, 26, 28, 30, 31, 32, 34])
        .collect();
    let registered: Vec<_> = descriptors.iter().map(|d| d.id).collect();
    if !exact(expected.clone(), registered.clone()) {
        // GroupBy / Distinct retain first occurrence order, even for duplicates.
        let mut duplicates = Vec::new();
        let mut unexpected = Vec::new();
        for (i, &rule) in registered.iter().enumerate() {
            if registered[..i].contains(&rule) {
                continue;
            }
            if registered[i + 1..].contains(&rule) {
                duplicates.push(id(rule));
            }
            if !expected.contains(&rule) {
                unexpected.push(id(rule));
            }
        }
        let missing: Vec<_> = expected
            .into_iter()
            .filter(|i| !registered.contains(i))
            .map(id)
            .collect();
        return Err(format!(
            "Rule catalog is incomplete or duplicated: missing=[{}] duplicated=[{}] unexpected=[{}].",
            missing.join(","),
            duplicates.join(","),
            unexpected.join(",")
        ));
    }
    let active = descriptors
        .iter()
        .filter(|d| matches!(d.life, Life::Active { .. }))
        .map(|d| d.id)
        .collect();
    if !exact(active, order.to_vec()) {
        return Err(
            "Rule execution order is not an exact, non-duplicated permutation of active rules."
                .into(),
        );
    }
    let mut rows = Vec::new();
    for d in descriptors {
        if let Life::Deferred(case) = d.life {
            let case = case.ok_or_else(|| format!("Deferred rule {} has no case id.", id(d.id)))?;
            rows.push(Deferred {
                rule: d.id,
                case,
                title: d.title,
            });
        }
    }
    Ok(rows)
}

type Text = Option<Vec<u16>>;

#[derive(Debug)]
pub struct Finding {
    pub path: Text,
    pub message: Text,
    pub effect: Option<i32>,
}

impl Finding {
    pub fn new(path: &str, message: &str, effect: Option<i32>) -> Self {
        Self {
            path: Some(path.encode_utf16().collect()),
            message: Some(message.encode_utf16().collect()),
            effect,
        }
    }
}

impl Descriptor {
    fn stamp(self, row: Finding) -> Result<Diagnostic> {
        let severity = if self.effect == BLOCK { 2 } else { 1 };
        let (severity, effect) =
            source_catalog::stamp(severity, self.effect, row.effect.unwrap_or(-1))
                .ok_or("invalid native finding metadata")?;
        Ok(Diagnostic {
            rule: self.id.into(),
            title: self.title.into(),
            severity,
            effect,
            path: render::Text(row.path),
            message: render::Text(row.message),
        })
    }
}

fn ordinal(left: &Text, right: &Text) -> Ordering {
    match (left, right) {
        (Some(a), Some(b)) => finding::ordinal(a, b).cmp(&0),
        _ => left.is_some().cmp(&right.is_some()),
    }
}

impl Completed {
    fn collect(
        descriptors: &[Descriptor],
        order: &[u8],
        visit: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<Self> {
        let run = || -> Result<Self> {
            let mut result = Self {
                deferred: validate(descriptors, order)?,
                ..Self::default()
            };
            visit(&mut result)?;
            // RuleId.Value is fixed-width ASCII. Ties preserve the original rows.
            result.diagnostics.sort_by(|a, b| {
                a.rule
                    .cmp(&b.rule)
                    .then_with(|| ordinal(&a.path.0, &b.path.0))
                    .then_with(|| ordinal(&a.message.0, &b.message.0))
            });
            result.executed.sort_unstable();
            result.skipped.sort_unstable();
            result.deferred.sort_by_key(|d| d.rule);
            Ok(result)
        };
        run().map_err(|message| format!("Rule catalog execution failed closed: {message}"))
    }

    fn run<C: FnMut() -> Option<Duration>, W: Write>(
        &mut self,
        d: Descriptor,
        timing: &mut Timing<C, W>,
        phase: impl FnOnce() -> Result<(Vec<Diagnostic>, Vec<Finding>)>,
    ) -> Result<()> {
        self.executed.push(d.id.into());
        // The path pre-pass shares the clock but only body findings affect
        // the per-rule status. A metadata error occurs after that measurement.
        let (pre, rows) = timing.measure(
            &format!("rule-sl-{:03}", d.id),
            |_| phase(),
            |(_, rows)| rows.iter().any(|r| r.effect.unwrap_or(d.effect) == BLOCK),
        )?;
        self.diagnostics.extend(pre);
        for row in rows {
            self.diagnostics.push(d.stamp(row)?);
        }
        Ok(())
    }
}

fn lookup(rule: u8) -> Result<Descriptor> {
    DEFAULT
        .iter()
        .find(|d| d.id == rule)
        .copied()
        .ok_or_else(|| {
            "Specified argument was out of the range of valid values. (Parameter 'id')".into()
        })
}

fn current<C: FnMut() -> Option<Duration>, W: Write>(
    timing: &mut Timing<C, W>,
    mut paths: impl FnMut() -> Result<Vec<Diagnostic>>,
    mut body: impl FnMut(u8) -> Result<Vec<Finding>>,
) -> Result<Completed> {
    Completed::collect(DEFAULT, PRIORITY, |set| {
        for &rule in PRIORITY {
            let d = lookup(rule)?;
            // The public check-current path uses CurrentRuleContext.Create with no selection.
            let has = matches!(d.life, Life::Active { current: true });
            if dispatch::phases(true, true, has, false, false, true, false) & 1 == 0 {
                set.skipped.push(rule.into());
                continue;
            }
            set.run(d, timing, || {
                let pre = if rule == 15 { paths()? } else { Vec::new() };
                Ok((pre, body(rule)?))
            })?;
        }
        Ok(())
    })
}

fn delta<C: FnMut() -> Option<Duration>, W: Write>(
    timing: &mut Timing<C, W>,
    ctx: &DeltaRuleContext<'_>,
    mut body: impl FnMut(DeltaRule) -> Result<Vec<Finding>>,
) -> Result<Completed> {
    Completed::collect(DEFAULT, PRIORITY, |set| {
        ctx.visit_rules(|rule, selected| {
            let Some(selected) = selected else {
                set.skipped.push(rule.into());
                return Ok(());
            };
            set.run(lookup(rule)?, timing, || Ok((Vec::new(), body(selected)?)))
        })
    })
}

// Run a transferred body only after visit_rules selects it. The other
// rules still require their caller, including when their findings are empty.
fn delta_body(
    ctx: &DeltaRuleContext<'_>,
    rule: DeltaRule,
    files: &indexmap::IndexMap<String, super::AuthenticatedModule>,
    root: &std::path::Path,
    managed: &std::path::Path,
    scan: impl FnMut(&str) -> Result<Vec<Vec<u16>>>,
    remaining: impl FnOnce(&DeltaRuleContext<'_>, DeltaRule) -> Result<Vec<Finding>>,
) -> Result<Vec<Finding>> {
    match rule {
        DeltaRule::Narrative => ctx.narrative_findings(scan),
        DeltaRule::Judge => ctx.judge_surface_revision_materialization(),
        DeltaRule::Imports => ctx.registration_import_direction(files, root, managed),
        DeltaRule::Anchors => ctx.resolvable_anchors(files),
        DeltaRule::Hearts => ctx.hearts_delta(),
        DeltaRule::ModuleState => ctx.module_state_findings(files),
        DeltaRule::Capacity => ctx.delta_capacity(),
        DeltaRule::Skeleton => ctx.blueprint_delta(),
        DeltaRule::Bootstrap => Ok(ctx
            .changes()
            .bootstrap_findings()?
            .into_iter()
            .map(|(path, message)| Finding::new(path, message, None))
            .collect()),
        DeltaRule::Duplicate => Ok(ctx
            .duplicate_advisory(files)?
            .into_iter()
            .map(|(path, message)| Finding::new(&path, &message, None))
            .collect()),
        DeltaRule::Utility => remaining(ctx, rule),
    }
}

impl super::CheckedScope {
    fn current_body(
        &self,
        rule: u8,
        managed: &std::path::Path,
        emissions: Option<&[DescribeLatexRecord<'_>]>,
        count: impl FnMut(&str) -> Result<[i32; 8]>,
    ) -> Result<Vec<Finding>> {
        match rule {
            1 => self.current_stratum_imports(),
            2 | 20 => crate::lean_closure::scoped_findings(rule, self.files(), |path| {
                self.inputs.current.files.contains_key(path)
            }),
            3 => self.current_capacity(managed),
            4 => self.current_mirrors(),
            6 => self.status_badges(),
            8 => self.current_hearts(),
            10 => self.current_generality(),
            11 => Ok(crate::finding_order::scoped_domains(
                self.inputs.current.files.keys(),
                &self.policy.domains,
            )),
            12 => self.current_headers(),
            15 => self.machine_fields(managed),
            19 => self.current_ledger(managed),
            21 => crate::finding_order::scoped_instantiation(self.inputs.current.files.keys()),
            23 => describe_latex(emissions),
            25 => self.blueprint_current(),
            26 => self.scribe_legacy_constructor_budget(count),
            _ => Err(format!("invalid native current rule: SL-{rule:03}")),
        }
    }

    /// Call only after successful Scribe verification. Supply the verified
    /// records in emission order, or None only when the optional verifier
    /// is absent. The trusted syntax scanner receives selected text only.
    pub fn current_rules(
        &self,
        managed: &std::path::Path,
        emissions: Option<&[DescribeLatexRecord<'_>]>,
        mut count: impl FnMut(&str) -> Result<[i32; 8]>,
    ) -> Output {
        let plane = &self.inputs.observations;
        stage::check_current(
            &mut timing::realtime(std::io::stderr()),
            plane,
            || {
                if self.delta().is_some() {
                    return Err("expected a current check".into());
                }
                Ok((
                    || {
                        crate::source_entry::rules::path_findings(
                            &self.inputs.current,
                            &self.policy,
                        )
                    },
                    move |rule| self.current_body(rule, managed, emissions, &mut count),
                ))
            },
            || self.canonicalize_current(),
        )
    }

    /// The validated protected comparison supplies both the registry and the
    /// iteration order. Only the trusted Scribe scanner sees selected source
    /// text. Its messages retain their original UTF-16 code units.
    pub fn delta_rules(
        &self,
        managed: &std::path::Path,
        mut scan: impl FnMut(&str) -> Result<Vec<Vec<u16>>>,
        mut body: impl FnMut(&DeltaRuleContext<'_>, DeltaRule) -> Result<Vec<Finding>>,
    ) -> Output {
        let plane = &self.inputs.observations;
        stage::check_delta(
            &mut timing::realtime(std::io::stderr()),
            plane,
            || {
                self.delta_context(managed)?
                    .ok_or_else(|| self.inputs.failure("expected a delta check".into()))
            },
            |ctx, rule| {
                delta_body(
                    ctx,
                    rule,
                    self.files(),
                    &self.inputs.root,
                    managed,
                    &mut scan,
                    &mut body,
                )
            },
        )
    }
}
