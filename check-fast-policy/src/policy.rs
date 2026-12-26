#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
#[derive(Clone, Copy)]
pub enum ArchitectureCase { TemporaryPaths, DiagnosticLines, Determinism, MarkerCount }

#[derive(Clone, Copy)]
pub enum Material { TemporaryFileSystem, Violations, BannedSymbols }

impl ArchitectureCase {
    /// The verifier and the count inspect the same proof file independently.
    pub fn material(self) -> (source: Material)
        ensures
            (source is TemporaryFileSystem) == (self is TemporaryPaths),
            (source is Violations) == (self is DiagnosticLines || self is MarkerCount),
            (source is BannedSymbols) == (self is Determinism),
    {
        match self {
            ArchitectureCase::TemporaryPaths => Material::TemporaryFileSystem,
            ArchitectureCase::DiagnosticLines | ArchitectureCase::MarkerCount => Material::Violations,
            ArchitectureCase::Determinism => Material::BannedSymbols,
        }
    }
}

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


pub fn window_start(index: usize, length: usize) -> (start: usize)
    ensures start == if index <= 2 || length <= 5 { 0int }
        else if index - 2 < length - 5 { index - 2 } else { length - 5 },
{
    if index <= 2 || length <= 5 { 0 }
    else if index - 2 < length - 5 { index - 2 } else { length - 5 }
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
// The grammar treats NUL as end-of-input. A one-byte control marker
// preserves literal spans without introducing a token or a delimiter.
pub open spec fn line_byte(s:Seq<u8>, i:int) -> u8 {
    if s[i]==0 {1}
    else if s[i]==13 && (i+1==s.len() || s[i+1]!=10) {10}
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
        let value=if s[i]==0 {1}
            else if s[i]==13 && (i+1==s.len() || s[i+1]!=10) {10}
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
pub fn string_start(index: usize, length: usize) -> (start: usize)
    ensures start <= index, start <= length,
        start == if index <= 20 || length <= 41 { 0int }
        else if index - 20 < length - 41 { index - 20 } else { length - 41 },
{
    if index <= 20 || length <= 41 { 0 }
    else if index - 20 < length - 41 { index - 20 } else { length - 41 }
}

pub fn directive_space(c:u32) -> (accepted:bool)
    ensures accepted == space(c),
{
    matches!(c, 9..=13 | 26 | 32 | 133 | 160 | 5760 | 8192..=8202 | 8232 | 8233 | 8239 | 8287 | 12288 | 65279)
}

pub enum Directive { Open, Close, Alternative, ElseIf, Other }

// The line view has already exposed all C# line boundaries. A directive
// requires # at the first non-whitespace character on its own line.
pub fn first_token(line:&[u32]) -> (start:usize)
    ensures
        start<=line.len(),
        forall|j:int| 0<=j<start ==> #[trigger] space(line@[j]),
        start<line.len() ==> !space(line@[start as int]),
{
    let mut i=0;
    while i<line.len()
        invariant i<=line.len(), forall|j:int| 0<=j<i ==> #[trigger] space(line@[j]),
        decreases line.len()-i,
    {
        if !directive_space(line[i]){return i;}
        i+=1;
    }
    i
}

pub open spec fn space(c:u32) -> bool {
    9 <= c <= 13 || c == 26 || c == 32 || c == 133 || c == 160
        || c == 5760 || 8192 <= c <= 8202 || c == 8232 || c == 8233 || c == 8239
        || c == 8287 || c == 12288 || c == 65279
}

pub fn directive(word:&[u8]) -> (kind:Directive)
    ensures
        (kind is Open) == (word@ == seq![105u8,102u8]),
        (kind is Close) == (word@ == seq![101u8,110u8,100u8,105u8,102u8]),
        (kind is Alternative) == (word@ == seq![101u8,108u8,115u8,101u8]),
        (kind is ElseIf) == (word@ == seq![101u8,108u8,105u8,102u8]),
        (kind is Other) == (!(kind is Open) && !(kind is Close) && !(kind is Alternative) && !(kind is ElseIf)),
{
    if same_bytes(word,&[105,102]) {Directive::Open}
    else if same_bytes(word,&[101,110,100,105,102]) {Directive::Close}
    else if same_bytes(word,&[101,108,115,101]) {Directive::Alternative}
    else if same_bytes(word,&[101,108,105,102]) {Directive::ElseIf}
    else {Directive::Other}
}

pub fn selected_span(open:usize,body:usize,alternative:Option<usize>,close:usize,after:usize,len:usize)
    -> (span:Option<(usize,usize,usize,usize)>)
    ensures
        span.is_some() == (open < body && body <= close && close < after && after <= len
            && (alternative.is_none() || body <= alternative.unwrap() <= close)),
        span.is_some() ==> span.unwrap() == (open,body,
            if alternative.is_some(){alternative.unwrap()}else{close},after),
{
    let boundary=match alternative {Some(position)=>position,None=>close};
    if open<body && body<=boundary && boundary<=close && close<after && after<=len{
        Some((open,body,boundary,after))
    }else{None}
}

pub fn directive_line(line:&[u32]) -> (found:bool)
    ensures found == (exists|i:int| 0<=i<line.len() && line@[i]==35
        && forall|j:int| 0<=j<i ==> #[trigger] space(line@[j])),
{
    let start=first_token(line);
    let yes=start<line.len() && line[start]==35;
    proof {
        if yes {
            assert(line@[start as int]==35);
            assert(forall|j:int| 0<=j<start ==> #[trigger] space(line@[j]));
        } else {
            assert forall|i:int| 0<=i<line.len() && line@[i]==35 implies
                !(forall|j:int| 0<=j<i ==> #[trigger] space(line@[j])) by {
                if i<start {assert(space(line@[i]));}
                else if i>start {assert(!space(line@[start as int]));}
            }
        }
    }
    yes
}

pub fn directive_padding(c:u32) -> (pad:bool)
    ensures pad == (space(c) && c!=10 && c!=13),
{
    c!=10 && c!=13 && directive_space(c)
}

// The projection has replaced all directive padding with ASCII spaces.
pub fn skip_padding(line:&[u8], from:usize) -> (i:usize)
    requires from <= line.len(),
    ensures
        from<=i<=line.len(), i<line.len() ==> line@[i as int]!=32,
        forall|j:int| from<=j<i ==> #[trigger] line@[j]==32,
{
    let mut i=from;
    while i<line.len() && line[i]==32
        invariant from<=i<=line.len(), forall|j:int| from<=j<i ==> #[trigger] line@[j]==32,
        decreases line.len()-i,
    {i+=1;}
    i
}

pub open spec fn word_char(c:u8) -> bool {
    65<=c<=90 || 97<=c<=122 || 48<=c<=57 || c==95
}

pub fn directive_event(line:&[u8]) -> (event:(usize,usize,usize,Directive))
    ensures
        event.0<=event.1<=line.len(),
        forall|i:int| 0<=i<event.0 ==> #[trigger] line@[i]==32,
        event.0<line.len() ==> line@[event.0 as int]!=32,
        event.0==line.len() || line@[event.0 as int]!=35 ==> event.3 is Other,
        event.0<line.len() && line@[event.0 as int]==35 ==> (
            event.0<event.1 && (event.1<line.len() ==> line@[event.1 as int]!=32)
            && forall|i:int| event.0<i<event.1 ==> #[trigger] line@[i]==32),
        event.1<=event.2<=line.len(),
        forall|i:int| event.1<=i<event.2 ==> word_char(#[trigger] line@[i]),
        event.0<event.1 && event.2<line.len() ==> !word_char(line@[event.2 as int]),
        (event.3 is Open) == (line@.subrange(event.1 as int,event.2 as int)==seq![105u8,102u8]),
        (event.3 is Close) == (line@.subrange(event.1 as int,event.2 as int)==seq![101u8,110u8,100u8,105u8,102u8]),
        (event.3 is Alternative) == (line@.subrange(event.1 as int,event.2 as int)==seq![101u8,108u8,115u8,101u8]),
        (event.3 is ElseIf) == (line@.subrange(event.1 as int,event.2 as int)==seq![101u8,108u8,105u8,102u8]),
        event.3 is ElseIf ==> event.1+4<=line.len()
            && line@.subrange(event.1 as int,event.1+4)==seq![101u8,108u8,105u8,102u8],
{
    let at=skip_padding(line,0);
    if at==line.len() || line[at]!=35 {
        assert(line@.subrange(at as int,at as int).len()==0);
        return (at,at,at,Directive::Other);
    }
    let first=skip_padding(line,at+1);
    let mut end=first;
    while end<line.len()
        invariant first<=end<=line.len(),
            forall|i:int| first<=i<end ==> word_char(#[trigger] line@[i]),
        ensures first<=end<=line.len(), end<line.len() ==> !word_char(line@[end as int]),
            forall|i:int| first<=i<end ==> word_char(#[trigger] line@[i]),
        decreases line.len()-end,
    {
        let c=line[end];
        if !matches!(c, 65..=90 | 97..=122 | 48..=57 | 95) {
            assert(!word_char(line@[end as int]));
            break;
        }
        end+=1;
    }
    let token=&line[first..end];
    let kind=directive(token);
    proof {
        assert(token@ =~= line@.subrange(first as int,end as int));
        if kind is ElseIf {assert(end==first+4);}
    }
    (at, first, end, kind)
}

// Depth counts nested conditionals below the currently disabled arm.
// Only a sibling alternative or the matching close terminates the mask.
pub enum Step { Continue(usize), Close(usize), Alternative(usize), ElseIf(usize,usize), Invalid }

pub fn disabled_step(depth:usize,kind:Directive,open:usize,at:usize,word:usize,stop:usize,len:usize)
    -> (result:Step)
    ensures
        (result is Invalid) == (open>=at || at>word || word>stop || stop>len
            || (kind is Open && depth==usize::MAX)
            || (kind is Alternative && depth==0 && open+8>stop)
            || (kind is ElseIf && depth==0 && word+4>stop)),
        !(result is Invalid) ==> (
            ((result is Close) == (depth==0 && kind is Close))
            && ((result is Alternative) == (depth==0 && kind is Alternative))
            && ((result is ElseIf) == (depth==0 && kind is ElseIf))),
        result is Continue ==> result->Continue_0 ==
            (if kind is Open {depth+1} else if kind is Close {depth-1} else {depth as int}),
        result is Close ==> result->Close_0==stop,
        result is Alternative ==> result->Alternative_0==stop && open+8<=stop,
        result is ElseIf ==> result->ElseIf_0==at && result->ElseIf_1==word && word+4<=stop,
{
    if open>=at || at>word || word>stop || stop>len {return Step::Invalid;}
    match kind {
        Directive::Open => if depth==usize::MAX {Step::Invalid} else {Step::Continue(depth+1)},
        Directive::Close => if depth==0 {Step::Close(stop)} else {Step::Continue(depth-1)},
        Directive::Alternative if depth==0 =>
            if stop-open<8 {Step::Invalid} else {Step::Alternative(stop)},
        Directive::ElseIf if depth==0 =>
            if stop-word<4 {Step::Invalid} else {Step::ElseIf(at,word)},
        _ => Step::Continue(depth),
    }
}

pub enum Token { Outside, Identifier, Keyword }

// The lexer supplies non-overlapping identifier spans in byte order.
// Only lexical spans determine whether a non-ASCII continuation belongs
// to an identifier, a directive keyword or the space between tokens.
pub fn token_role(words: &[(usize,usize)], offset: usize, directive: bool) -> (role: Token)
    ensures
        (role is Outside) == !(exists|i:int| 0<=i<words.len()
            && (#[trigger] words@[i]).0 <= offset < words@[i].1),
        (role is Keyword) == (directive && words.len()>0
            && words@[0].0 <= offset < words@[0].1),
        (role is Identifier) == (!(role is Outside) && !(role is Keyword)),
{
    let mut i=0;
    while i<words.len()
        invariant i<=words.len(),
            forall|j:int| 0<=j<i ==> !((#[trigger] words@[j]).0 <= offset < words@[j].1),
        decreases words.len()-i,
    {
        let (start,end)=words[i];
        if start <= offset && offset < end {
            assert(words@[i as int].0 <= offset < words@[i as int].1);
            if i==0 && directive {return Token::Keyword;}
            return Token::Identifier;
        }
        i+=1;
    }
    Token::Outside
}


// xUnit string differences escape these specific characters after clipping.
// Values without a shorthand survive unchanged, including other C0 controls.
pub fn escape_code(ch:u32) -> (letter:Option<u8>)
    ensures
        letter.is_none() == !(ch==0 || 7<=ch<=13 || ch==92),
        ch==0 ==> letter==Some(48u8),
        ch==7 ==> letter==Some(97u8),
        ch==8 ==> letter==Some(98u8),
        ch==9 ==> letter==Some(116u8),
        ch==10 ==> letter==Some(110u8),
        ch==11 ==> letter==Some(118u8),
        ch==12 ==> letter==Some(102u8),
        ch==13 ==> letter==Some(114u8),
        ch==92 ==> letter==Some(92u8),
{
    match ch {
        0=>Some(48),7=>Some(97),8=>Some(98),9=>Some(116),10=>Some(110),
        11=>Some(118),12=>Some(102),13=>Some(114),92=>Some(92),
        _=>None,
    }
}

// Both fragments are on a single directive line. The expression must
// consume the entire line between the keyword and an optional // comment.
pub fn condition_envelope(before:&[u8], after:&[u8]) -> (result:(bool,usize))
    ensures
        result.1<=after.len(),
        forall|j:int| 0<=j<result.1 ==> #[trigger] after@[j]==32,
        result.1<after.len() ==> after@[result.1 as int]!=32,
        result.0 == (before.len()>=2 && before@[0]==105 && before@[1]==102
            && (forall|j:int| 2<=j<before.len() ==> #[trigger] before@[j]==32)
            && (result.1==after.len() || (result.1+1<after.len()
                && after@[result.1 as int]==47 && after@[result.1+1]==47))),
{
    let i=skip_padding(after,0);
    if before.len()<2 || before[0]!=105 || before[1]!=102 {return (false,i);}
    let prefix=skip_padding(before,2);
    if prefix!=before.len(){assert(before@[prefix as int]!=32);return (false,i);}
    let complete=i==after.len() || (after.len()-i>=2 && after[i]==47 && after[i+1]==47);
    (complete,i)
}

// A directive keyword must have its literal spelling, even when the
// identifier ValueText of a longer token has the same prefix.
pub fn identifier_projection(role:Token,format:bool) -> (map:bool)
    ensures map == (role is Keyword || (role is Identifier && format)),
{
    match role {
        Token::Outside=>false,
        Token::Keyword=>true,
        Token::Identifier=>format,
    }
}
}
