//! SL-031 changed-content decisions. The issued first-freeze command has a
//! separate contract and remains the authority for newly frozen modules.
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start { MissingReport, NoneDeclared, Ordinary, Instance, Premises, Consumer, References }

// UtilityKind uses 0..4, with Checker at 2 and NumericReduction at 3.
pub fn start(report: bool, kind: i32, refutes: bool, consumer: bool,
    instance: bool, premises: bool) -> (action: Start)
    ensures
        (action is MissingReport) == !report,
        (action is NoneDeclared) == (report && kind == 0),
        (action is Ordinary) == (report && !refutes && (kind == 1 || kind == 4)),
        (action is Instance) == (report && !refutes && kind == 2 && !instance),
        (action is Premises) == (report && !refutes && kind == 3 && !premises),
        (action is Consumer) == (report && !refutes && kind == 3 && premises && !consumer),
        (action is References) == (report && kind != 0 && (refutes ||
            (kind != 1 && kind != 4 && (kind != 2 || instance)
                && (kind != 3 || (premises && consumer))))),
{
    if !report { Start::MissingReport }
    else if kind == 0 { Start::NoneDeclared }
    else if refutes { Start::References }
    else if kind == 1 || kind == 4 { Start::Ordinary }
    else if kind == 2 && !instance { Start::Instance }
    else if kind == 3 && !premises { Start::Premises }
    else if kind == 3 && !consumer { Start::Consumer }
    else { Start::References }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof { MissingPair, Mismatch, Declarations, NoEvidence, NotClosed, Accepted }

pub fn proof(pair: bool, aligned: bool, valid: bool, evidence: bool, closed: bool)
    -> (action: Proof)
    ensures
        (action is MissingPair) == !pair,
        (action is Mismatch) == (pair && !aligned),
        (action is Declarations) == (pair && aligned && !valid),
        (action is NoEvidence) == (pair && aligned && valid && !evidence),
        (action is NotClosed) == (pair && aligned && valid && evidence && !closed),
        (action is Accepted) == (pair && aligned && valid && evidence && closed),
{
    if !pair { Proof::MissingPair }
    else if !aligned { Proof::Mismatch }
    else if !valid { Proof::Declarations }
    else if !evidence { Proof::NoEvidence }
    else if !closed { Proof::NotClosed }
    else { Proof::Accepted }
}

pub fn valid_reply(target: bool, finding: bool, prefix: bool, module: bool, line: bool)
    -> (valid: bool)
    ensures valid == (target && (!finding || (prefix && module && line))),
{
    target && (!finding || (prefix && module && line))
}

}
