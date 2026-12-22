#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::bootstrap::matches;
#[cfg(verus_keep_ghost)]
use super::bootstrap::occurs;

verus! {

// Ordinal UTF-16 prefixes, including the trailing slash.
pub open spec fn actions(path: Seq<u16>) -> bool {
    occurs(path, seq![46u16, 103, 105, 116, 104, 117, 98, 47], false, 0)
    || occurs(path, seq![116u16, 111, 111, 108, 115, 47, 99, 105, 47, 119, 111, 114, 107, 102, 108, 111, 119, 115, 47], false, 0)
    || occurs(path, seq![116u16, 111, 111, 108, 115, 47, 99, 105, 47, 97, 99, 116, 105, 111, 110, 115, 47], false, 0)
}

pub open spec fn surface(path: Seq<u16>) -> bool {
    actions(path)
    || occurs(path, seq![116u16, 111, 111, 108, 115, 47, 115, 99, 114, 105, 112, 116, 115, 47, 119, 111, 114, 107, 102, 108, 111, 119, 47], false, 0)
}

pub open spec fn yaml(path: Seq<u16>) -> bool {
    actions(path) && (
        occurs(path, seq![46u16, 121, 109, 108], false, path.len() - 4)
        || occurs(path, seq![46u16, 121, 97, 109, 108], false, path.len() - 5))
}

fn is_actions(path: &[u16]) -> (hit: bool)
    ensures hit == actions(path@),
{
    let github = [46u16, 103, 105, 116, 104, 117, 98, 47];
    let workflows = [116u16, 111, 111, 108, 115, 47, 99, 105, 47, 119, 111, 114, 107, 102, 108, 111, 119, 115, 47];
    let actions = [116u16, 111, 111, 108, 115, 47, 99, 105, 47, 97, 99, 116, 105, 111, 110, 115, 47];
    matches(path, &github, 1, false) || matches(path, &workflows, 1, false)
        || matches(path, &actions, 1, false)
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Opaque, Affected, Shell, Yaml, Done, Failed }

pub fn start(path: &[u16]) -> (step: Step)
    ensures
        (step == Step::Opaque) == surface(path@),
        (step == Step::Done) == !surface(path@),
{
    let scripts = [116u16, 111, 111, 108, 115, 47, 115, 99, 114, 105, 112, 116, 115, 47, 119, 111, 114, 107, 102, 108, 111, 119, 47];
    if is_actions(path) || matches(path, &scripts, 1, false) { Step::Opaque }
    else { Step::Done }
}

// Scope is a singleton. Changed paths use their original order, including deletions.
pub fn any(names: &[&[u16]]) -> (hit: bool)
    ensures hit == (exists|i: int| 0 <= i < names.len() && surface(#[trigger] names@[i]@)),
{
    let mut i = 0usize;
    while i < names.len()
        invariant
            i <= names.len(),
            forall|j: int| 0 <= j < i ==> !surface(#[trigger] names@[j]@),
        decreases names.len() - i,
    {
        if let Step::Opaque = start(names[i]) {
            assert(surface(names@[i as int]@));
            return true;
        }
        i += 1;
    }
    false
}

// Only a positive impact answer may request text. A scanner has no Boolean result.
pub fn advance(path: &[u16], step: Step, reply: i32) -> (next: Step)
    ensures
        next != Step::Opaque,
        (next == Step::Affected) == (step == Step::Opaque && reply == 0),
        (next == Step::Yaml) == (step == Step::Affected && reply == 1 && yaml(path@)),
        (next == Step::Shell) == (step == Step::Affected && reply == 1 && !yaml(path@)),
        (next == Step::Done) == ((step == Step::Opaque && reply == 1)
            || ((step == Step::Affected || step == Step::Yaml || step == Step::Shell)
                && reply == 0)),
        (next == Step::Failed) == (reply < 0 || reply > 1
            || ((step == Step::Yaml || step == Step::Shell) && reply != 0)
            || step == Step::Done || step == Step::Failed),
{
    match step {
        Step::Opaque if reply == 0 => Step::Affected,
        Step::Opaque if reply == 1 => Step::Done,
        Step::Affected if reply == 1 => {
            let yml = [46u16, 121, 109, 108];
            let yaml = [46u16, 121, 97, 109, 108];
            if is_actions(path) && (matches(path, &yml, 2, false) || matches(path, &yaml, 2, false)) {
                Step::Yaml
            } else { Step::Shell }
        },
        Step::Affected if reply == 0 => Step::Done,
        Step::Shell if reply == 0 => Step::Done,
        Step::Yaml if reply == 0 => Step::Done,
        _ => Step::Failed,
    }
}

}
