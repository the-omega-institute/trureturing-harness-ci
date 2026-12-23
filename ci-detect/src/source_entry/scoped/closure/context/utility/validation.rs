//! Changed content validates declarations, but consumer reachability belongs
//! to first freeze. A target is resolved only by a unique included last name.
use super::{Snapshot, admission::Files, process, wide};
use crate::{
    policy::{
        module_state,
        utility_admission::{self as policy, Proof, Start},
    },
    source_entry::{
        Result,
        frozen_record::AXIOMS,
        scoped::{Declaration, utility},
    },
};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

pub(super) fn tasks(snapshot: &Snapshot, mut visit: impl FnMut(&str, &str) -> bool) -> Result<()> {
    static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new("TASK (D5-T[0-9]{4})").unwrap());
    for (path, file) in &snapshot.files {
        if !module_state::scope(&wide(path)) {
            continue;
        }
        for m in TASK.captures_iter(process::strict(file.bytes())?) {
            if !visit(path, &m[1]) {
                return Ok(());
            }
        }
    }
    Ok(())
}

pub(super) fn resolve<'a>(rows: &'a [Declaration], gid: &str) -> Option<&'a Declaration> {
    let selector = gid.rsplit_once('.')?.1;
    let mut found = rows
        .iter()
        .filter(|d| d.include_in_statement && d.name.rsplit('.').next() == Some(selector));
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

pub(super) fn changed(
    snapshot: &Snapshot,
    files: &Files,
    path: &str,
    d: &utility::Declaration<'_>,
) -> Result<Option<String>> {
    let failure = |code: &str, detail: &str| {
        let space = if detail.is_empty() { "" } else { " " };
        Some(format!("UTILITY-{code} module={path}{space}{detail}"))
    };
    let unknown = |detail: &str| failure("INPUT-UNKNOWN", detail);
    let module = files.get(path);
    match policy::start(
        module.is_some(),
        d.kind_id(),
        d.refutes,
        d.basis == "consumer",
        d.instance,
        d.premises,
    ) {
        Start::MissingReport => return Ok(unknown("reason=current-lean-report-missing")),
        Start::NoneDeclared => return Ok(None),
        Start::Ordinary => {
            return Ok(failure(
                "ORDINARY-INSTANCE-BANNED",
                "reason=ordinary-positive-instances-require-refutation",
            ));
        }
        Start::Instance => return Ok(failure("INSTANCE-MISSING", "")),
        Start::Premises => return Ok(failure("PREMISES-MISSING", "")),
        Start::Consumer => {
            return Ok(failure(
                "SYNTAX",
                "reason=numeric-reduction-requires-consumer-or-refutes",
            ));
        }
        Start::References => (),
    }
    let mut resolved = HashMap::new();
    for (target, &gid) in d.paths.iter().zip(&d.references) {
        let Some(row) = files.get(target) else {
            return Ok(unknown(&format!(
                "target_module={target} reason=current-lean-report-missing"
            )));
        };
        let Some(item) = resolve(&row.row().declarations, gid) else {
            return Ok(failure("TARGET-DANGLING", &format!("target={gid}")));
        };
        resolved.insert(gid, (target, item));
    }
    if d.target.starts_with("atom:") {
        return Ok(failure(
            "TARGET-DANGLING",
            &format!("target={} reason=use-a-local-task-or-declaration", d.target),
        ));
    }
    if let Some(code) = d.target.strip_prefix("task:") {
        let mut owners = HashMap::new();
        let mut conflict = false;
        tasks(snapshot, |p, c| {
            conflict = owners
                .insert(c.to_owned(), p.to_owned())
                .is_some_and(|old| old != p);
            !conflict
        })?;
        if conflict {
            return Ok(unknown("reason=ambiguous-task-owner"));
        }
        if !owners.contains_key(code) {
            return Ok(failure("TARGET-DANGLING", &format!("target={}", d.target)));
        }
    }
    if !d.refutes {
        return Ok(None);
    }
    let pair = d.claim.zip(d.result);
    let aligned = pair.is_some_and(|(claim, result)| {
        claim != result
            && resolved
                .get(result)
                .is_some_and(|(target, _)| *target == path)
            && d.target.strip_prefix("gid:").is_none_or(|v| v == claim)
    });
    let valid = |gid: &str, kind: &str| {
        let Some((_, d)) = resolved.get(gid) else {
            return false;
        };
        d.kind == kind && d.axioms.iter().all(|a| AXIOMS.contains(&a.as_str()))
    };
    let checked = aligned
        && pair.is_some_and(|(claim, result)| valid(result, "theorem") && valid(claim, "def"));
    let evidence = module.and_then(|m| m.row().refutation.as_ref());
    let closed = evidence.is_some_and(|e| {
        Some((e.claim.as_str(), e.result.as_str())) == pair && e.is_closed_negation
    });
    let invalid = |s: &str| failure("REFUTATION-INVALID", s);
    Ok(
        match policy::proof(pair.is_some(), aligned, checked, evidence.is_some(), closed) {
            Proof::MissingPair => invalid("reason=claim-and-result-required"),
            Proof::Mismatch => invalid("reason=claim-result-target-mismatch"),
            Proof::Declarations => invalid("reason=invalid-result-or-claim-declaration"),
            Proof::NoEvidence => failure(
                "REFUTATION-EVIDENCE-MISSING",
                "reason=current-typed-refutation-evidence-required",
            ),
            Proof::NotClosed => invalid("reason=not-a-closed-proof-of-not-claim"),
            Proof::Accepted => None,
        },
    )
}
