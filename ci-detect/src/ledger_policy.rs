#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route { Other, Json, Yaml, Chronicle, Tower, GovernedJson, GovernedYaml }

// Resolution is performed on every non-auxiliary file, even one with no
// scanner. The exact tower path is always governed and takes precedence.
pub fn route(tower: bool, resolved: bool, json: bool, yaml: bool, chronicle: bool)
    -> (r: Route)
    ensures
        (r == Route::Tower) == tower,
        (r == Route::GovernedJson) == (!tower && resolved && json),
        (r == Route::Json) == (!tower && !resolved && json),
        (r == Route::GovernedYaml) == (!tower && resolved && !json && yaml),
        (r == Route::Yaml) == (!tower && !resolved && !json && yaml),
        (r == Route::Chronicle) == (!tower && !json && !yaml && chronicle),
        (r == Route::Other) == (!tower && !json && !yaml && !chronicle),
{
    if tower { Route::Tower }
    else if json { if resolved { Route::GovernedJson } else { Route::Json } }
    else if yaml { if resolved { Route::GovernedYaml } else { Route::Yaml } }
    else if chronicle { Route::Chronicle }
    else { Route::Other }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format { Clean, Bom, Whitespace, Ending }

// The order is independent of JSON property order. The CLR looks up only
// the requested key and keeps the current JsonElement for subsequent probes.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Kind, Type, Category, RecordType, Anomalies, Exceptions, Failures, Tensions,
    Anomaly, Exception, Failure, Tension, Unresolved,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Lookup, Exists, Strict, Bearing, State, Text, ArrayLength, ObjectAny,
    Next, Open, Closed, Unknown, Invalid,
}

pub fn fields() -> (order: [Field; 13])
    ensures order@ == seq![
        Field::Kind, Field::Type, Field::Category, Field::RecordType,
        Field::Anomalies, Field::Exceptions, Field::Failures, Field::Tensions,
        Field::Anomaly, Field::Exception, Field::Failure, Field::Tension, Field::Unresolved],
{
    [Field::Kind, Field::Type, Field::Category, Field::RecordType,
        Field::Anomalies, Field::Exceptions, Field::Failures, Field::Tensions,
        Field::Anomaly, Field::Exception, Field::Failure, Field::Tension, Field::Unresolved]
}

pub fn first(field: Field) -> (step: Step)
    ensures
        step == Step::Lookup || step == Step::Exists,
        (step == Step::Exists) == (field == Field::Anomalies || field == Field::Exceptions
            || field == Field::Failures || field == Field::Tensions),
{
    match field {
        Field::Anomalies | Field::Exceptions | Field::Failures | Field::Tensions => Step::Exists,
        _ => Step::Lookup,
    }
}

pub enum Action {
    Finish(i32),
    Ask(usize, Field, Step),
}

// Only Next consumes a new field. Follow-up queries stay on the last
// lookup. All four terminal outcomes stop before any later property.
pub fn advance(order: &[Field], used: usize, step: Step) -> (action: Action)
    requires used <= order.len(), used == 0 ==> step == Step::Next,
    ensures match action {
        Action::Finish(code) => {
            &&& -1 <= code <= 3
            &&& (code == -1) == (step == Step::Invalid)
            &&& (code == 0) == (step == Step::Next && used == order.len())
            &&& (code == 1) == (step == Step::Open)
            &&& (code == 2) == (step == Step::Closed)
            &&& (code == 3) == (step == Step::Unknown)
        },
        Action::Ask(n, field, query) => {
            &&& 0 < n <= order.len() && field == order@[n - 1]
            &&& query != Step::Open && query != Step::Closed && query != Step::Unknown
                && query != Step::Invalid && query != Step::Next
            &&& if step == Step::Next {
                &&& n == used + 1
                &&& query == Step::Lookup || query == Step::Exists
                &&& (query == Step::Exists) == (field == Field::Anomalies || field == Field::Exceptions
                    || field == Field::Failures || field == Field::Tensions)
            } else { n == used && query == step }
        },
    },
{
    match step {
        Step::Invalid => Action::Finish(-1),
        Step::Open => Action::Finish(1),
        Step::Closed => Action::Finish(2),
        Step::Unknown => Action::Finish(3),
        Step::Next => if used == order.len() { Action::Finish(0) }
            else { Action::Ask(used + 1, order[used], first(order[used])) },
        _ => Action::Ask(used, order[used - 1], step),
    }
}

pub open spec fn singular(field: Field) -> bool {
    field == Field::Anomaly || field == Field::Exception || field == Field::Failure
        || field == Field::Tension || field == Field::Unresolved
}

// System.Text.Json.JsonValueKind, with Undefined for an absent key.
// A numeric value, including zero, is open without converting the number.
pub fn lookup(field: Field, kind: i32) -> (step: Step)
    ensures
        (step == Step::Invalid) == (kind < 0 || kind > 7),
        (step == Step::Strict) == (field == Field::Kind && kind == 3),
        (step == Step::Bearing) == (!singular(field) && field != Field::Kind && kind == 3),
        (step == Step::ObjectAny) == (singular(field) && kind == 1),
        (step == Step::ArrayLength) == (singular(field) && kind == 2),
        (step == Step::Text) == (singular(field) && kind == 3),
        (step == Step::Open) == (singular(field) && (kind == 4 || kind == 5)),
        (step == Step::Next) == (0 <= kind <= 7 && (if singular(field) {
            kind == 0 || kind == 6 || kind == 7
        } else { kind != 3 })),
{
    if !matches!(kind, 0..=7) { return Step::Invalid; }
    match field {
        Field::Anomaly | Field::Exception | Field::Failure | Field::Tension | Field::Unresolved =>
            match kind {
                1 => Step::ObjectAny,
                2 => Step::ArrayLength,
                3 => Step::Text,
                4 | 5 => Step::Open,
                _ => Step::Next,
            },
        Field::Kind => if kind == 3 { Step::Strict } else { Step::Next },
        _ => if kind == 3 { Step::Bearing } else { Step::Next },
    }
}

// Only a strict kind match may read state. The same decoded kind is
// tested against the broader pattern only on a miss.
pub fn answer(probe: Step, value: i32) -> (step: Step)
    ensures
        (step == Step::State) == (probe == Step::Strict && value == 1),
        (step == Step::Bearing) == (probe == Step::Strict && value == 0),
        (step == Step::Unknown) == ((probe == Step::Bearing || probe == Step::Exists) && value == 1),
        (step == Step::Open) == ((probe == Step::ObjectAny && value == 1)
            || (probe == Step::ArrayLength && value > 0)),
        (step == Step::Next) == (value == 0 && (probe == Step::ObjectAny
            || probe == Step::ArrayLength || probe == Step::Exists || probe == Step::Bearing)),
        (step == Step::Invalid) == !(if probe == Step::ArrayLength { value >= 0 }
            else { (value == 0 || value == 1) && (probe == Step::Strict || probe == Step::Bearing
                || probe == Step::Exists || probe == Step::ObjectAny) }),
{
    if value < 0 || (value > 1 && !matches!(probe, Step::ArrayLength)) { return Step::Invalid; }
    match probe {
        Step::Strict => if value == 1 { Step::State } else { Step::Bearing },
        Step::Bearing | Step::Exists => if value == 1 { Step::Unknown } else { Step::Next },
        Step::ArrayLength | Step::ObjectAny => if value > 0 { Step::Open } else { Step::Next },
        _ => Step::Invalid,
    }
}

// State and an individual anomaly string have different closed vocabularies.
pub fn string_step(state: bool, text: &[u16], resolved: &[u16], unresolved: &[u16],
    none: &[u16]) -> (step: Step)
    ensures
        (step == Step::Closed) == (state && text@ == resolved@),
        (step == Step::Unknown) == (state && text@ != resolved@ && text@ != unresolved@),
        (step == Step::Open) == (if state { text@ != resolved@ && text@ == unresolved@ }
            else { text.len() > 0 && text@ != none@ && text@ != resolved@ }),
        (step == Step::Next) == (!state && (text.len() == 0 || text@ == none@ || text@ == resolved@)),
{
    if state {
        if super::finding::ordinal(text, resolved) == 0 { Step::Closed }
        else if super::finding::ordinal(text, unresolved) == 0 { Step::Open }
        else { Step::Unknown }
    } else if text.is_empty() || super::finding::ordinal(text, none) == 0
        || super::finding::ordinal(text, resolved) == 0 { Step::Next }
    else { Step::Open }
}

pub open spec fn single_lf(text: Seq<u16>) -> bool {
    text.len() > 0 && text.last() == 10
        && (text.len() == 1 || text[text.len() - 2] != 10)
}

pub fn format(text: &[u16], bom: bool, trailing: bool, cr: bool) -> (f: Format)
    ensures
        (f == Format::Bom) == bom,
        (f == Format::Whitespace) == (!bom && (trailing || cr)),
        (f == Format::Ending) == (!bom && !trailing && !cr && !single_lf(text@)),
        (f == Format::Clean) == (!bom && !trailing && !cr && single_lf(text@)),
{
    let n = text.len();
    if bom { Format::Bom }
    else if trailing || cr { Format::Whitespace }
    else if n == 0 || text[n - 1] != 10 || (n >= 2 && text[n - 2] == 10) { Format::Ending }
    else { Format::Clean }
}

pub open spec fn trailing_at(text: Seq<u16>, i: int) -> bool {
    0 <= i < text.len() && (text[i] == 32 || text[i] == 9 || text[i] == 13)
        && (i + 1 == text.len() || text[i + 1] == 10)
}

// Array.FindIndex + 1 reports line zero for an internal CR without
// trailing whitespace. Keep the sentinel separate from the first line.
pub fn first_trailing(text: &[u16]) -> (end: usize)
    ensures
        end <= text.len(),
        end < text.len() ==> trailing_at(text@, end as int),
        forall|i: int| 0 <= i < end ==> !#[trigger] trailing_at(text@, i),
{
    let mut i = 0usize;
    while i < text.len()
        invariant
            i <= text.len(),
            forall|j: int| 0 <= j < i ==> !#[trigger] trailing_at(text@, j),
        decreases text.len() - i,
    {
        if (text[i] == 32 || text[i] == 9 || text[i] == 13)
            && (i + 1 == text.len() || text[i + 1] == 10) { return i; }
        i += 1;
    }
    i
}

} // verus!
