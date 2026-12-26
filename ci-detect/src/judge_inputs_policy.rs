#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::bootstrap::matches;
#[cfg(verus_keep_ghost)]
use super::bootstrap::occurs;
use super::finding::ordinal;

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

fn scanner(path: &[u16]) -> (mode: Step)
    ensures
        (mode == Step::Yaml) == yaml(path@),
        (mode == Step::Shell) == !yaml(path@),
{
    let yml = [46u16, 121, 109, 108];
    let yaml = [46u16, 121, 97, 109, 108];
    if is_actions(path) && (matches(path, &yml, 2, false) || matches(path, &yaml, 2, false)) {
        Step::Yaml
    } else { Step::Shell }
}

// An author asks about all tracked surface paths, independent of the delta.
pub fn author_step(path: &[u16]) -> (mode: Step)
    ensures
        (mode == Step::Done) == !surface(path@),
        (mode == Step::Yaml) == (surface(path@) && yaml(path@)),
        (mode == Step::Shell) == (surface(path@) && !yaml(path@)),
{
    match start(path) {
        Step::Opaque => scanner(path),
        _ => Step::Done,
    }
}

// A completed record contributes one file even when it has no findings.
pub fn add_record(files: u64, findings: u64, count: u64) -> (next: Option<(u64, u64)>)
    ensures
        next.is_some() == (files < u64::MAX && findings + count <= u64::MAX),
        next.is_some() ==> next.unwrap().0 == files + 1 && next.unwrap().1 == findings + count,
{
    if files == u64::MAX || count > u64::MAX - findings {
        None
    } else {
        Some((files + 1, findings + count))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Engine { Explicit, Built, Missing }

// An unusable explicit candidate never falls through to a different build.
pub fn select_engine(explicit: bool, supplied: bool, built: bool) -> (choice: Engine)
    ensures
        (choice == Engine::Explicit) == (explicit && supplied),
        (choice == Engine::Built) == (!explicit && built),
        (choice == Engine::Missing) == (if explicit { !supplied } else { !built }),
{
    if explicit {
        if supplied { Engine::Explicit } else { Engine::Missing }
    } else if built { Engine::Built } else { Engine::Missing }
}

// The initial predecessor is empty. Each subsequent path must strictly follow
// the preceding path in the same ordinal order used by the author scanner.
pub fn next_file(
    files: u64, findings: u64, complete: bool, previous: &[u16], path: &[u16], count: u64,
) -> (next: Option<(u64, u64)>)
    ensures
        next.is_some() == (!complete && super::finding::before(previous@, path@)
            && files < u64::MAX && findings + count <= u64::MAX),
        next.is_some() ==> next.unwrap().0 == files + 1 && next.unwrap().1 == findings + count,
{
    if complete || ordinal(previous, path) != -1 { None }
    else { add_record(files, findings, count) }
}

pub fn finish_scan(complete: bool, files: u64, findings: u64, reported_files: u64, reported_findings: u64)
    -> (ok: bool)
    ensures ok == (!complete && files == reported_files && findings == reported_findings),
{
    !complete && files == reported_files && findings == reported_findings
}

// Only valid EOF plus a successful candidate process permits a result line.
pub fn verdict(complete: bool, success: bool, findings: u64) -> (code: Option<u8>)
    ensures
        code.is_some() == (complete && success),
        code == Some(0u8) <==> complete && success && findings == 0,
        code == Some(1u8) <==> complete && success && findings > 0,
{
    if !complete || !success { None }
    else if findings == 0 { Some(0) } else { Some(1) }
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
        Step::Affected if reply == 1 => scanner(path),
        Step::Affected if reply == 0 => Step::Done,
        Step::Shell if reply == 0 => Step::Done,
        Step::Yaml if reply == 0 => Step::Done,
        _ => Step::Failed,
    }
}

// Pair replies: 0 ends an enumerator. All other keys (including complex
// keys) are ordinary unless the entire decoded UTF-16 scalar matches.
pub fn yaml_key(key: &[u16]) -> (code: i32)
    ensures
        1 <= code <= 6,
        (code == 2) == (key@ == seq![117u16, 115, 101, 115]),
        (code == 3) == (key@ == seq![119u16, 105, 116, 104]),
        (code == 4) == (key@ == seq![99u16, 111, 109, 109, 97, 110, 100]),
        (code == 5) == (key@ == seq![114u16, 117, 110]),
        (code == 6) == (key@ == seq![114u16, 101, 102]),
{
    if ordinal(key, &[117u16, 115, 101, 115]) == 0 { 2 } // uses
    else if ordinal(key, &[119u16, 105, 116, 104]) == 0 { 3 } // with
    else if ordinal(key, &[99u16, 111, 109, 109, 97, 110, 100]) == 0 { 4 } // command
    else if ordinal(key, &[114u16, 117, 110]) == 0 { 5 } // run
    else if ordinal(key, &[114u16, 101, 102]) == 0 { 6 } // ref
    else { 1 }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YamlStep {
    Root, Deep, First, Kind, OpenJob, JobKey, SaveWith, CloseJob, OpenWith, CommandKey,
    CloseWith, OpenMap, Pair, Key, Value, OpenSequence, Item, Close,
    RunScalar, CommandScalar, RefScalar, Pattern, BadRef, BadRun, BadCommand, Style, Shell,
    // Internal control states never cross the callback boundary.
    Leave, Done, Failed,
}

#[derive(Clone, Copy)]
pub struct YamlState {
    pub step: YamlStep,
    pub uses: bool,
    pub command: bool,
    pub offset: i32,
}

// The stack contains one continuation per parent, including the document
// enumerator. Resolve depth before asking the CLR about reference identity.
pub fn yaml_enter(stack: &mut Vec<YamlStep>, resume: YamlStep, limit: usize) -> (step: YamlStep)
    ensures
        stack@ == old(stack)@.push(resume),
        step == (if old(stack).len() > limit { YamlStep::Deep } else { YamlStep::First }),
{
    let deep = stack.len() > limit;
    stack.push(resume);
    if deep { YamlStep::Deep } else { YamlStep::First }
}

pub fn yaml_leave(stack: &mut Vec<YamlStep>) -> (step: YamlStep)
    ensures
        old(stack).len() == 0 ==> step == YamlStep::Failed,
        old(stack).len() > 0 ==> old(stack)@ == stack@.push(step),
{
    match stack.pop() { Some(s) => s, None => YamlStep::Failed }
}

// Each mapping first looks for uses and remembers the last with value.
// The command enumeration is independent of the ordinary children pass.
pub open spec fn pair_route(step: YamlStep, key: i32) -> YamlStep {
    if key < 0 || key > 6 { YamlStep::Failed }
    else { match step {
        YamlStep::JobKey => if key == 0 { YamlStep::CloseJob } else if key == 3 { YamlStep::SaveWith } else { YamlStep::JobKey },
        YamlStep::CommandKey => if key == 0 { YamlStep::CloseWith } else if key == 4 { YamlStep::CommandScalar } else { YamlStep::CommandKey },
        YamlStep::Pair => if key == 0 { YamlStep::Close } else if key == 5 { YamlStep::RunScalar }
            else if key == 6 { YamlStep::RefScalar } else { YamlStep::Key },
        _ => YamlStep::Failed,
    } }
}

pub fn yaml_pair(step: YamlStep, key: i32) -> (next: YamlStep)
    ensures next == pair_route(step, key),
{
    if !matches!(key, 0..=6) { return YamlStep::Failed; }
    match step {
        YamlStep::JobKey => match key {
            0 => YamlStep::CloseJob, 3 => YamlStep::SaveWith, _ => YamlStep::JobKey,
        },
        YamlStep::CommandKey => match key {
            0 => YamlStep::CloseWith, 4 => YamlStep::CommandScalar, _ => YamlStep::CommandKey,
        },
        YamlStep::Pair => match key {
            0 => YamlStep::Close, 5 => YamlStep::RunScalar, 6 => YamlStep::RefScalar, _ => YamlStep::Key,
        },
        _ => YamlStep::Failed,
    }
}

// Boolean probes return 0/1. Side effects acknowledge with 0. Only run
// and command reject a non-scalar. A non-scalar ref recurses as an ordinary pair.
pub open spec fn yaml_route(s: YamlState, r: i32) -> YamlStep {
    match s.step {
        _ if r < 0 => YamlStep::Failed,
        YamlStep::Root => if r == 0 { YamlStep::Done } else if r == 1 { YamlStep::Root } else { YamlStep::Failed },
        YamlStep::First => if r == 0 { YamlStep::Leave } else if r == 1 { YamlStep::Kind } else { YamlStep::Failed },
        YamlStep::Kind => if r == 0 { YamlStep::Leave } else if r == 1 { YamlStep::OpenJob }
            else if r == 2 { YamlStep::OpenSequence } else { YamlStep::Failed },
        YamlStep::JobKey | YamlStep::CommandKey | YamlStep::Pair => pair_route(s.step, r),
        YamlStep::Style => YamlStep::Shell,
        _ if r > 1 => YamlStep::Failed,
        YamlStep::OpenWith => if r == 1 { YamlStep::CommandKey } else { YamlStep::OpenMap },
        YamlStep::RunScalar => if r == 1 { YamlStep::Style } else { YamlStep::BadRun },
        YamlStep::CommandScalar => if r == 1 { YamlStep::Style } else { YamlStep::BadCommand },
        YamlStep::RefScalar => if r == 1 { YamlStep::Pattern } else { YamlStep::Key },
        YamlStep::Pattern => if r == 1 { YamlStep::BadRef } else { YamlStep::Pair },
        _ if r != 0 => YamlStep::Failed,
        YamlStep::Deep | YamlStep::Close => YamlStep::Leave,
        YamlStep::OpenJob | YamlStep::SaveWith => YamlStep::JobKey,
        YamlStep::CloseJob => if s.uses { YamlStep::OpenWith } else { YamlStep::OpenMap },
        YamlStep::CloseWith => YamlStep::OpenMap,
        YamlStep::OpenMap | YamlStep::BadRun | YamlStep::BadRef => YamlStep::Pair,
        YamlStep::BadCommand => YamlStep::CommandKey,
        YamlStep::Shell => if s.command { YamlStep::CommandKey } else { YamlStep::Pair },
        YamlStep::OpenSequence => YamlStep::Item,
        YamlStep::Item => YamlStep::Close,
        _ => YamlStep::Failed,
    }
}

pub fn yaml_next(s: YamlState, reply: i32) -> (n: YamlState)
    ensures
        n.step == yaml_route(s, reply),
        n.uses == (s.step != YamlStep::OpenJob && (s.uses || (s.step == YamlStep::JobKey && reply == 2))),
        n.command == (s.step == YamlStep::CommandScalar || (s.step == YamlStep::Style && s.command)),
        n.offset == (if s.step == YamlStep::Style && (reply == 4 || reply == 5) { 1int } else { 0int }),
{
    let step = match (s.step, reply) {
        (YamlStep::Root, 0) => YamlStep::Done,
        (YamlStep::Root, 1) => YamlStep::Root,
        (YamlStep::Deep | YamlStep::First | YamlStep::Kind | YamlStep::Close, 0) => YamlStep::Leave,
        (YamlStep::First, 1) => YamlStep::Kind,
        (YamlStep::Kind, 1) => YamlStep::OpenJob,
        (YamlStep::Kind, 2) => YamlStep::OpenSequence,
        (YamlStep::OpenJob | YamlStep::SaveWith, 0) => YamlStep::JobKey,
        (YamlStep::JobKey | YamlStep::CommandKey | YamlStep::Pair, _) => yaml_pair(s.step, reply),
        (YamlStep::CloseJob, 0) if s.uses => YamlStep::OpenWith,
        (YamlStep::CloseJob | YamlStep::OpenWith | YamlStep::CloseWith, 0) => YamlStep::OpenMap,
        (YamlStep::OpenWith, 1) | (YamlStep::BadCommand, 0) => YamlStep::CommandKey,
        (YamlStep::OpenMap | YamlStep::BadRef | YamlStep::BadRun | YamlStep::Pattern, 0) => YamlStep::Pair,
        (YamlStep::OpenSequence, 0) => YamlStep::Item,
        (YamlStep::Item, 0) => YamlStep::Close,
        (YamlStep::RunScalar, 0) => YamlStep::BadRun,
        (YamlStep::CommandScalar, 0) => YamlStep::BadCommand,
        (YamlStep::RunScalar | YamlStep::CommandScalar, 1) => YamlStep::Style,
        (YamlStep::RefScalar, 0) => YamlStep::Key,
        (YamlStep::RefScalar, 1) => YamlStep::Pattern,
        (YamlStep::Pattern, 1) => YamlStep::BadRef,
        (YamlStep::Style, _) if reply >= 0 => YamlStep::Shell,
        (YamlStep::Shell, 0) => if s.command { YamlStep::CommandKey } else { YamlStep::Pair },
        _ => YamlStep::Failed,
    };
    YamlState {
        step,
        uses: !matches!(s.step, YamlStep::OpenJob) && (s.uses || (matches!(s.step, YamlStep::JobKey) && reply == 2)),
        command: matches!(s.step, YamlStep::CommandScalar) || (matches!(s.step, YamlStep::Style) && s.command),
        // YamlDotNet ScalarStyle.Literal and Folded.
        offset: if matches!(s.step, YamlStep::Style) && matches!(reply, 4 | 5) { 1 } else { 0 },
    }
}

// Walk both members of an ordinary pair, resuming its enumerator only
// after the value. Terminal callbacks cannot open another node on failure.
pub fn yaml_child(step: YamlStep, reply: i32) -> (continuation: Option<YamlStep>)
    ensures
        (continuation == Some(YamlStep::Root)) == (step == YamlStep::Root && reply == 2),
        (continuation == Some(YamlStep::Value)) == (step == YamlStep::Key && reply == 0),
        (continuation == Some(YamlStep::Pair)) == (step == YamlStep::Value && reply == 0),
        (continuation == Some(YamlStep::Item)) == (step == YamlStep::Item && reply == 1),
        continuation.is_some() ==> reply >= 0 && (
            continuation == Some(YamlStep::Root) || continuation == Some(YamlStep::Value)
            || continuation == Some(YamlStep::Pair) || continuation == Some(YamlStep::Item)),
{
    match (step, reply) {
        (YamlStep::Root, 2) => Some(YamlStep::Root),
        (YamlStep::Key, 0) => Some(YamlStep::Value),
        (YamlStep::Value, 0) => Some(YamlStep::Pair),
        (YamlStep::Item, 1) => Some(YamlStep::Item),
        _ => None,
    }
}

pub fn yaml_tick(s: YamlState, reply: i32, stack: &mut Vec<YamlStep>, limit: usize) -> (n: YamlState)
    ensures
        reply < 0 ==> n.step == YamlStep::Failed && stack@ == old(stack)@,
        n.offset == (if s.step == YamlStep::Style && (reply == 4 || reply == 5) { 1int } else { 0int }),
        s.step == YamlStep::Root && reply == 2 ==> stack@ == old(stack)@.push(YamlStep::Root),
        s.step == YamlStep::Item && reply == 1 ==> stack@ == old(stack)@.push(YamlStep::Item),
        s.step == YamlStep::Key && reply == 0 ==> stack@ == old(stack)@.push(YamlStep::Value),
        s.step == YamlStep::Value && reply == 0 ==> stack@ == old(stack)@.push(YamlStep::Pair),
        if s.step == YamlStep::Root && reply == 2 || s.step == YamlStep::Item && reply == 1
            || (s.step == YamlStep::Key || s.step == YamlStep::Value) && reply == 0 {
            !n.uses && !n.command && n.step == (if old(stack).len() > limit { YamlStep::Deep } else { YamlStep::First })
        } else if yaml_route(s, reply) == YamlStep::Leave {
            if old(stack).len() > 0 { old(stack)@ == stack@.push(n.step) }
            else { n.step == YamlStep::Failed }
        } else {
            stack@ == old(stack)@ && n.step == yaml_route(s, reply)
                && n.uses == (s.step != YamlStep::OpenJob && (s.uses || (s.step == YamlStep::JobKey && reply == 2)))
                && n.command == (s.step == YamlStep::CommandScalar || (s.step == YamlStep::Style && s.command))
        },
{
    if let Some(parent) = yaml_child(s.step, reply) {
        return YamlState { step: yaml_enter(stack, parent, limit), uses: false, command: false, offset: 0 };
    }
    let mut next = yaml_next(s, reply);
    if matches!(next.step, YamlStep::Leave) {
        next.step = yaml_leave(stack);
    }
    next
}

// The lexer and the ordinal tables stay with their owner. A word is read
// only at the current cursor, never for a skipped value or a verb operand.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandQuery { Word, Keyword, Flag, Value, Name, Glued, Verb }

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch { Ignore, UnknownOption, DynamicVerb, Managed, Failed }

#[derive(Clone, Copy)]
pub struct CommandWord {
    pub len: usize,
    pub name: usize,
    pub assignment: bool,
    pub bang: bool,
    pub time: bool,
    pub coproc: bool,
    pub git: bool,
    pub dollar: bool,
    pub dash: bool,
}

pub open spec fn identifier(c: u16, i: int) -> bool {
    65 <= c <= 90 || 97 <= c <= 122 || c == 95 || (i > 0 && 48 <= c <= 57)
}

// Stop at the first '='. The option name is the whole word if there is
// no nonempty prefix. Assignment identifiers use ASCII code units only.
fn before_equals(word: &[u16]) -> (result: (usize, bool))
    ensures
        result.0 <= word.len(),
        result.0 < word.len() ==> word@[result.0 as int] == 61,
        forall|j: int| 0 <= j < result.0 ==> #[trigger] word@[j] != 61,
        result.1 == (0 < result.0 < word.len()
            && forall|j: int| 0 <= j < result.0 ==> identifier(#[trigger] word@[j], j)),
{
    let mut i = 0usize;
    let mut valid = true;
    while i < word.len() && word[i] != 61
        invariant
            i <= word.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] word@[j] != 61,
            valid == (forall|j: int| 0 <= j < i ==> identifier(#[trigger] word@[j], j)),
        decreases word.len() - i,
    {
        let c = word[i];
        valid = valid && (matches!(c, 65..=90 | 97..=122 | 95) || (i > 0 && matches!(c, 48..=57)));
        i += 1;
    }
    (i, valid && i > 0 && i < word.len())
}

pub fn command_word(word: &[u16]) -> (w: CommandWord)
    ensures
        w.len == word.len(), w.name <= w.len,
        word.len() > 0 && word@[0] == 61 ==> w.name == w.len,
        w.name < w.len ==> 0 < w.name && word@[w.name as int] == 61,
        word.len() > 0 && word@[0] != 61 ==>
            forall|j: int| 0 <= j < w.name ==> #[trigger] word@[j] != 61,
        w.assignment == (w.name < w.len
            && forall|j: int| 0 <= j < w.name ==> identifier(#[trigger] word@[j], j)),
        w.bang == (word.len() == 1 && word@[0] == 33),
        w.time == (word@ == seq![116u16, 105, 109, 101]),
        w.coproc == (word@ == seq![99u16, 111, 112, 114, 111, 99]),
        w.git == (word@ == seq![103u16, 105, 116]
            || occurs(word@, seq![47u16, 103, 105, 116], false, word.len() - 4)),
        w.dollar == (exists|i: int| #[trigger] occurs(word@, seq![36u16], false, i)),
        w.dash == (word.len() > 0 && word@[0] == 45),
{
    let (equals, assignment) = before_equals(word);
    let marker = [36u16];
    assert(marker@ =~= seq![36u16]);
    CommandWord {
        len: word.len(),
        name: if equals > 0 { equals } else { word.len() },
        assignment,
        bang: word.len() == 1 && word[0] == 33,
        time: ordinal(word, &[116u16, 105, 109, 101]) == 0,
        coproc: ordinal(word, &[99u16, 111, 112, 114, 111, 99]) == 0,
        git: ordinal(word, &[103u16, 105, 116]) == 0 || matches(word, &[47u16, 103, 105, 116], 2, false),
        dollar: matches(word, &marker, 3, false),
        dash: !word.is_empty() && word[0] == 45,
    }
}

pub trait CommandReader {
    spec fn token(&self, index: i32) -> Option<CommandWord>;
    spec fn answer(&self, query: CommandQuery, index: i32, len: usize) -> i32;

    fn word(&self, index: i32) -> (w: Option<CommandWord>)
        requires index >= 0,
        ensures w == self.token(index);

    fn lookup(&self, query: CommandQuery, index: i32, len: usize) -> (reply: i32)
        requires index >= 0, query != CommandQuery::Word,
        ensures reply == self.answer(query, index, len);
}

#[derive(Clone, Copy)]
enum Phase { Prefix, Time, Coproc, Literal, Dynamic }

#[derive(Clone, Copy)]
enum Move { Next(Phase), SkipValue, End(Dispatch) }

spec fn option_route<R: CommandReader>(reader: &R, i: i32, w: CommandWord, phase: Phase) -> Move {
    let flag = reader.answer(CommandQuery::Flag, i, w.len);
    let value = reader.answer(CommandQuery::Value, i, w.len);
    let name = reader.answer(CommandQuery::Name, i, w.name);
    let glued = reader.answer(CommandQuery::Glued, i, 2);
    if flag == 1 { Move::Next(phase) }
    else if flag != 0 { Move::End(Dispatch::Failed) }
    else if value == 1 { Move::SkipValue }
    else if value != 0 { Move::End(Dispatch::Failed) }
    else if name == 1 { Move::Next(phase) }
    else if name != 0 { Move::End(Dispatch::Failed) }
    else if w.len > 2 && glued == 1 { Move::Next(phase) }
    else if w.len > 2 && glued != 0 { Move::End(Dispatch::Failed) }
    else if phase == Phase::Dynamic { Move::End(Dispatch::Ignore) }
    else { Move::End(Dispatch::UnknownOption) }
}

fn option<R: CommandReader>(reader: &R, i: i32, w: CommandWord, phase: Phase) -> (m: Move)
    requires i >= 0,
    ensures m == option_route(reader, i, w, phase),
{
    match reader.lookup(CommandQuery::Flag, i, w.len) {
        0 => (), 1 => return Move::Next(phase), _ => return Move::End(Dispatch::Failed),
    }
    match reader.lookup(CommandQuery::Value, i, w.len) {
        0 => (), 1 => return Move::SkipValue, _ => return Move::End(Dispatch::Failed),
    }
    match reader.lookup(CommandQuery::Name, i, w.name) {
        0 => (), 1 => return Move::Next(phase), _ => return Move::End(Dispatch::Failed),
    }
    if w.len > 2 {
        match reader.lookup(CommandQuery::Glued, i, 2) {
            0 => (), 1 => return Move::Next(phase), _ => return Move::End(Dispatch::Failed),
        }
    }
    Move::End(if matches!(phase, Phase::Dynamic) { Dispatch::Ignore } else { Dispatch::UnknownOption })
}

spec fn route<R: CommandReader>(reader: &R, i: i32, more: bool, p: Phase) -> Move {
    match reader.token(i) {
        None => Move::End(Dispatch::Failed),
        Some(w) => {
            let prefix = reader.answer(CommandQuery::Keyword, i, w.len);
            let verb = reader.answer(CommandQuery::Verb, i, w.len);
            if p == Phase::Literal || p == Phase::Dynamic {
                if w.dash { option_route(reader, i, w, p) }
                else if p == Phase::Literal && w.dollar { Move::End(Dispatch::DynamicVerb) }
                else if verb == 1 { Move::End(Dispatch::Managed) }
                else if verb == 0 { Move::End(Dispatch::Ignore) }
                else { Move::End(Dispatch::Failed) }
            } else if p == Phase::Time && w.dash { Move::Next(Phase::Time) }
            else if p == Phase::Coproc && more && !w.git && !w.dash { Move::Next(Phase::Prefix) }
            else if w.bang || w.assignment { Move::Next(Phase::Prefix) }
            else if w.time { Move::Next(Phase::Time) }
            else if w.coproc { Move::Next(Phase::Coproc) }
            else if prefix == 1 { Move::Next(Phase::Prefix) }
            else if prefix != 0 { Move::End(Dispatch::Failed) }
            else if w.git { Move::Next(Phase::Literal) }
            else if w.dollar { Move::Next(Phase::Dynamic) }
            else { Move::End(Dispatch::Ignore) }
        },
    }
}

fn command_move<R: CommandReader>(reader: &R, i: i32, more: bool, p: Phase) -> (m: Move)
    requires i >= 0,
    ensures m == route(reader, i, more, p),
{
    let Some(w) = reader.word(i) else { return Move::End(Dispatch::Failed); };
    match p {
        Phase::Literal | Phase::Dynamic => {
            if w.dash { return option(reader, i, w, p); }
            if matches!(p, Phase::Literal) && w.dollar { return Move::End(Dispatch::DynamicVerb); }
            Move::End(match reader.lookup(CommandQuery::Verb, i, w.len) {
                0 => Dispatch::Ignore, 1 => Dispatch::Managed, _ => Dispatch::Failed,
            })
        },
        Phase::Time if w.dash => Move::Next(Phase::Time),
        Phase::Coproc if more && !w.git && !w.dash => Move::Next(Phase::Prefix),
        _ if w.bang || w.assignment => Move::Next(Phase::Prefix),
        _ if w.time => Move::Next(Phase::Time),
        _ if w.coproc => Move::Next(Phase::Coproc),
        _ => match reader.lookup(CommandQuery::Keyword, i, w.len) {
            1 => Move::Next(Phase::Prefix),
            0 if w.git => Move::Next(Phase::Literal),
            0 if w.dollar => Move::Next(Phase::Dynamic),
            0 => Move::End(Dispatch::Ignore),
            _ => Move::End(Dispatch::Failed),
        },
    }
}

// An exact value option consumes its next word without inspecting it.
// A terminal result carries the original index, including on first failure.
spec fn selection<R: CommandReader>(reader: &R, i: i32, count: i32, p: Phase) -> (Dispatch, i32)
    decreases count - i,
{
    if i >= count { (Dispatch::Ignore, count) }
    else { match route(reader, i, i + 1 < count, p) {
        Move::End(result) => (result, i),
        Move::Next(next) => selection(reader, (i + 1) as i32, count, next),
        Move::SkipValue => if i + 1 < count { selection(reader, (i + 2) as i32, count, p) }
            else { (Dispatch::Ignore, count) },
    } }
}

pub closed spec fn command_selection<R: CommandReader>(reader: &R, count: i32) -> (Dispatch, i32) {
    selection(reader, 0, count, Phase::Prefix)
}

pub fn judge_command<R: CommandReader>(reader: &R, count: i32) -> (out: (Dispatch, i32))
    requires count >= 0,
    ensures
        out == command_selection(reader, count),
        0 <= out.1 <= count,
        out.0 != Dispatch::Ignore ==> out.1 < count,
{
    let mut i = 0i32;
    let mut phase = Phase::Prefix;
    while i < count
        invariant
            0 <= i <= count,
            selection(reader, 0, count, Phase::Prefix) == selection(reader, i, count, phase),
        decreases count - i,
    {
        match command_move(reader, i, i + 1 < count, phase) {
            Move::End(result) => return (result, i),
            Move::Next(next) => { phase = next; i += 1; },
            Move::SkipValue => { i += 1; if i < count { i += 1; } },
        }
    }
    (Dispatch::Ignore, count)
}

}
