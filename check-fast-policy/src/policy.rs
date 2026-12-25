#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub fn same_bytes(left: &[u8], right: &[u8]) -> (equal: bool)
    ensures equal == (left@ == right@),
{
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len()
        invariant
            i <= left.len(), left.len() == right.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] left@[j] == right@[j],
        decreases left.len() - i,
    {
        if left[i] != right[i] {
            return false;
        }
        i += 1;
    }
    assert(left@ =~= right@);
    true
}

pub fn proof_rows_match(expected: &[usize], actual: &[usize]) -> (matched: bool)
    ensures matched == (expected@ == actual@),
{
    if expected.len() != actual.len() { return false; }
    let mut i = 0;
    while i < expected.len()
        invariant
            i <= expected.len(), expected.len() == actual.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] expected@[j] == actual@[j],
        decreases expected.len() - i,
    {
        if expected[i] != actual[i] { return false; }
        i += 1;
    }
    assert(expected@ =~= actual@);
    true
}

pub fn compilation_proof_matches(compiler_rejected: bool, expected: bool, all_errors_match: bool, marked_lines_match: bool) -> (accepted: bool)
    ensures accepted == (compiler_rejected && expected && all_errors_match && marked_lines_match),
{
    compiler_rejected && expected && all_errors_match && marked_lines_match
}

pub open spec fn count(lines: Seq<bool>) -> nat
    decreases lines.len()
{
    if lines.len() == 0 {
        0
    } else {
        count(lines.drop_last()) + if lines.last() { 1nat } else { 0nat }
    }
}

pub fn count_marked(lines: &[bool]) -> (total: usize)
    ensures total == count(lines@), total <= lines.len(),
{
    let mut total: usize = 0;
    let mut i = 0;
    while i < lines.len()
        invariant
            i <= lines.len(),
            total <= i,
            total == count(lines@.take(i as int)),
        decreases lines.len() - i,
    {
        proof {
            let prefix = lines@.take(i + 1);
            assert(prefix.drop_last() =~= lines@.take(i as int));
            assert(prefix.last() == lines@[i as int]);
        }
        if lines[i] { total += 1; }
        i += 1;
    }
    assert(lines@.take(lines.len() as int) =~= lines@);
    total
}

pub fn contains_entry(entries: &[&[u8]], required: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| 0 <= i < entries.len() && #[trigger] entries@[i]@ == required@),
{
    let mut i = 0;
    while i < entries.len()
        invariant
            i <= entries.len(),
            forall|k: int| 0 <= k < i ==> #[trigger] entries@[k]@ != required@,
        decreases entries.len() - i,
    {
        if same_bytes(entries[i], required) {
            assert(entries@[i as int]@ == required@);
            return true;
        }
        i += 1;
    }
    false
}

pub fn marker_count(count: usize) -> (ok: bool)
    ensures ok == (count == 27),
{
    count == 27
}

// Every entry is an ordinal comparison against the corresponding requirement.
pub fn first_mismatch(matches: &[bool]) -> (index: usize)
    ensures
        index <= matches.len(),
        forall|i: int| 0 <= i < index ==> #[trigger] matches@[i],
        index < matches.len() ==> !matches@[index as int],
        (index == matches.len()) == (forall|i: int| 0 <= i < matches.len() ==> #[trigger] matches@[i]),
{
    let mut i = 0;
    while i < matches.len()
        invariant i <= matches.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] matches@[j],
        decreases matches.len() - i,
    {
        if !matches[i] { return i; }
        i += 1;
    }
    i
}

pub fn filter_matches(actual: usize, requirements: &[bool]) -> (ok: bool)
    ensures ok == (actual == 4 && requirements.len() == 4 &&
        forall|i: int| 0 <= i < requirements.len() ==> #[trigger] requirements@[i]),
{
    actual == 4 && requirements.len() == 4 && first_mismatch(requirements) == 4
}

pub fn single(count: usize) -> (ok: bool)
    ensures ok == (count == 1),
{
    count == 1
}

pub fn either(value: &[u8], left: &[u8], right: &[u8]) -> (ok: bool)
    ensures ok == (value@ == left@ || value@ == right@),
{
    same_bytes(value, left) || same_bytes(value, right)
}

pub enum PathDecision {
    Accepted, NoArgument, NotInvocation, WrongGuard, NoParameter, WrongArity, WrongPath,
}

// These facts come from a single invocation in the direct wrapper method.
// The order is observable when several assertions would fail.
pub fn check_path(exempt: bool, argument: bool, invocation: bool, guard: bool,
                  parameter: bool, arity: usize, same_path: bool) -> (result: PathDecision)
    ensures
        (result is Accepted) == (exempt || (argument && invocation && guard && parameter && arity == 1 && same_path)),
        (result is NoArgument) == (!exempt && !argument),
        (result is NotInvocation) == (!exempt && argument && !invocation),
        (result is WrongGuard) == (!exempt && argument && invocation && !guard),
        (result is NoParameter) == (!exempt && argument && invocation && guard && !parameter),
        (result is WrongArity) == (!exempt && argument && invocation && guard && parameter && arity != 1),
        (result is WrongPath) == (!exempt && argument && invocation && guard && parameter && arity == 1 && !same_path),
{
    if exempt { PathDecision::Accepted }
    else if !argument { PathDecision::NoArgument }
    else if !invocation { PathDecision::NotInvocation }
    else if !guard { PathDecision::WrongGuard }
    else if !parameter { PathDecision::NoParameter }
    else if arity != 1 { PathDecision::WrongArity }
    else if !same_path { PathDecision::WrongPath }
    else { PathDecision::Accepted }
}


pub open spec fn defined(history: Seq<(&[u8], bool)>, name: Seq<u8>) -> bool
    decreases history.len()
{
    if history.len() == 0 { false }
    else if history.last().0@ == name { history.last().1 }
    else { defined(history.drop_last(), name) }
}

pub fn lookup(history: &[(&[u8], bool)], name: &[u8]) -> (enabled: bool)
    ensures enabled == defined(history@, name@),
{
    let mut n = history.len();
    assert(history@.take(n as int) =~= history@);
    while n > 0
        invariant
            n <= history.len(),
            defined(history@, name@) == defined(history@.take(n as int), name@),
        decreases n,
    {
        let (key, value) = history[n-1];
        proof {
            let prefix = history@.take(n as int);
            assert(prefix.last() == history@[n-1]);
            assert(prefix.drop_last() =~= history@.take(n-1));
            reveal_with_fuel(defined, 2);
        }
        if same_bytes(key,name) { return value; }
        n -= 1;
    }
    false
}

// Project syntax to an expression before evaluating symbols or branches.
pub enum Condition {
    Name(Vec<u8>), Literal(bool), Not(Box<Condition>),
    Equal(Box<Condition>, Box<Condition>), Different(Box<Condition>, Box<Condition>),
    And(Box<Condition>, Box<Condition>), Or(Box<Condition>, Box<Condition>),
}

pub open spec fn meaning(c: Condition, h: Seq<(&[u8],bool)>) -> bool
    decreases c
{
    match c {
        Condition::Name(n) => defined(h,n@),
        Condition::Literal(value) => value,
        Condition::Not(a) => !meaning(*a,h),
        Condition::Equal(a,b) => meaning(*a,h) == meaning(*b,h),
        Condition::Different(a,b) => meaning(*a,h) != meaning(*b,h),
        Condition::And(a,b) => meaning(*a,h) && meaning(*b,h),
        Condition::Or(a,b) => meaning(*a,h) || meaning(*b,h),
    }
}

pub fn evaluate(c: &Condition, h: &[(&[u8],bool)]) -> (enabled: bool)
    ensures enabled == meaning(*c,h@),
    decreases c,
{
    match c {
        Condition::Name(n) => lookup(h,n.as_slice()),
        Condition::Literal(value) => *value,
        Condition::Not(a) => !evaluate(a,h),
        Condition::Equal(a,b) => evaluate(a,h) == evaluate(b,h),
        Condition::Different(a,b) => evaluate(a,h) != evaluate(b,h),
        Condition::And(a,b) => evaluate(a,h) && evaluate(b,h),
        Condition::Or(a,b) => evaluate(a,h) || evaluate(b,h),
    }
}

// A directive stream begins at the first #if. The first balanced prefix
// contains the entire conditional, including nested directives.
pub open spec fn balanced(events: Seq<bool>, n: nat) -> bool {
    n > 0 && n <= events.len() && 2 * count(events.take(n as int)) == n
}

pub fn matching_end(events: &[bool]) -> (end: Option<usize>)
    ensures
        end.is_none() ==> (forall |i: int| 0 < i <= events.len() ==> !#[trigger] balanced(events@, i as nat)),
        end.is_some() ==> end.unwrap() < events.len() && balanced(events@,(end.unwrap()+1) as nat)
            && (forall |j:int| 0 < j <= end.unwrap() ==> !#[trigger] balanced(events@,j as nat)),
{
    let mut opens = 0usize;
    let mut i=0;
    while i < events.len()
        invariant
            opens <= i <= events.len(),
            opens == count(events@.take(i as int)),
            forall |j:int| 0 < j <= i ==> !#[trigger] balanced(events@, j as nat),
        decreases events.len() - i,
    {
        proof {
            let prefix = events@.take(i+1);
            assert(prefix.drop_last() =~= events@.take(i as int));
            assert(prefix.last() == events@[i as int]);
        }
        if events[i] { opens+=1; }
        i+=1;
        if opens == i-opens {return Some(i-1);}
        assert(!balanced(events@,i as nat));
    }
    None
}

pub enum Branch { First, Alternative, ElseIf, Disabled }
pub fn select_branch(enabled: bool, alternative: bool, elif: bool) -> (choice: Branch)
    ensures
        (choice is First) == enabled,
        (choice is Alternative) == (!enabled && alternative && !elif),
        (choice is ElseIf) == (!enabled && alternative && elif),
        (choice is Disabled) == (!enabled && !alternative),
{
    if enabled { Branch::First }
    else if !alternative { Branch::Disabled }
    else if elif { Branch::ElseIf }
    else { Branch::Alternative }
}

pub fn window_start(index: usize, length: usize) -> (start: usize)
    ensures start == if index <= 2 || length <= 5 { 0int }
        else if index - 2 < length - 5 { index - 2 } else { length - 5 },
{
    if index <= 2 || length <= 5 { 0 }
    else if index - 2 < length - 5 { index - 2 } else { length - 5 }
}

pub fn outer_arm(events: &[bool]) -> (outer: bool)
    ensures outer == (2 * count(events@) == events.len() + 1),
{
    let opens = count_marked(events);
    opens > 0 && opens - 1 == events.len() - opens
}

pub fn symbol(name: Vec<u8>, yes:&[u8], no:&[u8]) -> (expression: Condition)
    ensures
        (expression is Literal) == (name@ == yes@ || name@ == no@),
        expression is Literal ==> expression->Literal_0 == (name@ == yes@),
        expression is Name ==> expression->Name_0@ == name@,
        expression is Name || expression is Literal,
{
    if same_bytes(name.as_slice(), yes) { Condition::Literal(true) }
    else if same_bytes(name.as_slice(), no) { Condition::Literal(false) }
    else { Condition::Name(name) }
}

pub fn blank(bytes: &mut [u8])
    ensures
        bytes.len() == old(bytes).len(),
        forall|i:int| 0 <= i < bytes.len() ==> #[trigger] bytes@[i] ==
            if old(bytes)@[i] == 10 || old(bytes)@[i] == 13 { old(bytes)@[i] } else { 32u8 },
{
    let mut i=0;
    while i < bytes.len()
        invariant
            i <= bytes.len(),
            bytes.len() == old(bytes).len(),
            forall|j:int| 0 <= j < i ==> #[trigger] bytes@[j] ==
                if old(bytes)@[j] == 10 || old(bytes)@[j] == 13 { old(bytes)@[j] } else { 32u8 },
            forall|j:int| i <= j < bytes.len() ==> #[trigger] bytes@[j] == old(bytes)@[j],
        decreases bytes.len() - i,
    {
        if bytes[i] != 10 && bytes[i] != 13 { bytes[i]=32; }
        i+=1;
    }
}

// Present all C# line boundaries to the parser as LF or CRLF, keeping
// every following byte at its original offset for raw expression spans.
pub open spec fn line_byte(s:Seq<u8>, i:int) -> u8 {
    if s[i]==13 && (i+1==s.len() || s[i+1]!=10) {10}
    else if s[i]==194 && i+1<s.len() && s[i+1]==133 {32}
    else if s[i]==133 && i>0 && s[i-1]==194 {10}
    else if s[i]==226 && i+2<s.len() && s[i+1]==128 && (s[i+2]==168 || s[i+2]==169) {32}
    else if s[i]==128 && i>0 && s[i-1]==226 && i+1<s.len() && (s[i+1]==168 || s[i+1]==169) {32}
    else if (s[i]==168 || s[i]==169) && i>=2 && s[i-2]==226 && s[i-1]==128 {10}
    else {s[i]}
}

pub fn line_view(s:&[u8]) -> (out:Vec<u8>)
    ensures
        out.len()==s.len(),
        forall|i:int| 0<=i<s.len() ==> #[trigger] out@[i]==line_byte(s@,i),
{
    let mut out=Vec::new();
    let mut i=0;
    while i<s.len()
        invariant out.len()==i, i<=s.len(),
            forall|j:int| 0<=j<i ==> #[trigger] out@[j]==line_byte(s@,j),
        decreases s.len()-i,
    {
        let value=if s[i]==13 && (i+1==s.len() || s[i+1]!=10) {10}
            else if s[i]==194 && i+1<s.len() && s[i+1]==133 {32}
            else if s[i]==133 && i>0 && s[i-1]==194 {10}
            else if (s[i]==226 && s.len()-i>2 && s[i+1]==128 && (s[i+2]==168 || s[i+2]==169))
                 || (s[i]==128 && i>0 && s[i-1]==226 && i+1<s.len() && (s[i+1]==168 || s[i+1]==169)) {32}
            else if (s[i]==168 || s[i]==169) && i>=2 && s[i-2]==226 && s[i-1]==128 {10}
            else {s[i]};
        out.push(value);
        i+=1;
    }
    out
}
}
