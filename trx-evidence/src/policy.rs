#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

use std::collections::{HashMap, HashSet};

verus! {

pub fn equal(a: &[u8], b: &[u8]) -> (matched: bool)
    ensures matched == (a@ == b@)
{
    if a.len() != b.len() { return false; }
    let mut pos = 0;
    while pos < a.len()
        invariant
            a.len() == b.len(), pos <= a.len(),
            forall|i:int| 0 <= i < pos ==> #[trigger] a@[i] == b@[i],
        decreases a.len() - pos,
    {
        if a[pos] != b[pos] { return false; }
        pos += 1;
    }
    assert(a@ =~= b@);
    true
}

pub fn summary_accepted(value: &[u8]) -> (accepted: bool)
    ensures accepted == (value@ == "Completed".spec_bytes() || value@ == "Passed".spec_bytes())
{
    equal(value, "Completed".as_bytes()) || equal(value, "Passed".as_bytes())
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Outcome { Passed, Skipped, Invalid }

pub fn outcome(value: &[u8]) -> (result: Outcome)
    ensures
        (result is Passed) == (value@ == "Passed".spec_bytes()),
        (result is Skipped) == (value@ != "Passed".spec_bytes() && value@ == "NotExecuted".spec_bytes()),
        (result is Invalid) == (value@ != "Passed".spec_bytes() && value@ != "NotExecuted".spec_bytes())
{
    if equal(value, "Passed".as_bytes()) { Outcome::Passed }
    else if equal(value, "NotExecuted".as_bytes()) { Outcome::Skipped }
    else { Outcome::Invalid }
}

// Validate the outcome set before consulting the optional counters.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Counts { UnknownOutcome, ExecutionMismatch, Accepted }

// None denotes a present counter whose decimal value failed to parse.
pub fn counter_matches(value: Option<i32>, is_passed: bool, executed: i32) -> (ok: bool)
    ensures ok == (value == Some(if is_passed { executed } else { 0i32 }))
{
    value == Some(if is_passed { executed } else { 0i32 })
}

pub fn unresolved(outcome: Outcome, guarded: bool) -> (yes: bool)
    ensures yes == (outcome is Skipped && guarded)
{
    matches!(outcome, Outcome::Skipped) && guarded
}

pub fn needs_method(result: Option<Outcome>) -> (needed: bool)
    ensures needed == (result == Some(Outcome::Passed))
{
    matches!(result, Some(Outcome::Passed))
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Identity { Class, Method, Assembly, Complete }

pub fn identity(has_class: bool, has_method: bool, has_storage: bool) -> (missing: Identity)
    ensures
        (missing is Class) == !has_class,
        (missing is Method) == (has_class && !has_method),
        (missing is Assembly) == (has_class && has_method && !has_storage),
        (missing is Complete) == (has_class && has_method && has_storage)
{
    if !has_class { Identity::Class }
    else if !has_method { Identity::Method }
    else if !has_storage { Identity::Assembly }
    else { Identity::Complete }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Verdict { Unresolved, Empty, Accept }

pub fn finish(unresolved: usize, executed: i32) -> (verdict: Verdict)
    ensures
        (verdict is Unresolved) == (unresolved != 0),
        (verdict is Empty) == (unresolved == 0 && executed == 0),
        (verdict is Accept) == (unresolved == 0 && executed != 0)
{
    if unresolved > 0 { Verdict::Unresolved }
    else if executed == 0 { Verdict::Empty }
    else { Verdict::Accept }
}


// The prefix length is arbitrary so the same proof covers the runtime literal.
pub fn has_prefix(value: &[u8], prefix: &[u8]) -> (found: bool)
    ensures found == (prefix.len() <= value.len() &&
        forall|i:int| 0 <= i < prefix.len() ==> #[trigger] value@[i] == prefix@[i])
{
    if value.len() < prefix.len() { return false; }
    let mut i = 0;
    while i < prefix.len()
        invariant
            i <= prefix.len(), prefix.len() <= value.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] value@[j] == prefix@[j],
        decreases prefix.len() - i,
    {
        if value[i] != prefix[i] { return false; }
        i += 1;
    }
    true
}

pub open spec fn successes(rows: Seq<Outcome>, n: nat) -> nat
    recommends n <= rows.len()
    decreases n
{
    if n == 0 { 0 }
    else { successes(rows, (n - 1) as nat) + if rows[n-1] is Passed { 1nat } else { 0nat } }
}

// Invoke after collecting all IDs. A duplicate ID precedes outcome validation.
pub fn validate_rows(rows: &[Outcome], executed: i32) -> (verdict: Counts)
    ensures
        (verdict is UnknownOutcome) == (exists|j:int| 0 <= j < rows.len() && #[trigger] rows@[j] is Invalid),
        !(verdict is UnknownOutcome) ==>
            ((verdict is Accepted) == (executed as int == successes(rows@, rows@.len())))
{
    let mut i: usize = 0;
    let mut passed: usize = 0;
    while i < rows.len()
        invariant
            i <= rows.len(), passed <= i,
            passed as int == successes(rows@, i as nat),
            forall|j:int| 0 <= j < i ==> !(#[trigger] rows@[j] is Invalid),
        decreases rows.len() - i,
    {
        match rows[i] {
            Outcome::Invalid => {
                assert(rows@[i as int] is Invalid);
                return Counts::UnknownOutcome;
            }
            Outcome::Passed => { passed += 1; }
            Outcome::Skipped => {}
        }
        assert(successes(rows@, (i+1) as nat) == passed as int);
        i += 1;
    }
    if executed < 0 || executed as usize != passed { Counts::ExecutionMismatch }
    else { Counts::Accepted }
}

// Outer None means absent. Inner None means present but not a signed integer.
// The first slot is passed, all later slots must be zero if present.
pub open spec fn valid_counter(c:Option<Option<i32>>, i:int, executed:i32) -> bool {
    c is None || c == Some(Some(if i == 0 { executed } else { 0i32 }))
}

pub fn first_bad_counter(values: &[Option<Option<i32>>], executed: i32) -> (index: usize)
    ensures
        index <= values.len(),
        forall|j:int| 0 <= j < index ==> valid_counter(#[trigger] values@[j],j,executed),
        index < values.len() ==> !valid_counter(values@[index as int],index as int,executed),
{
    let mut i = 0;
    while i < values.len()
        invariant
            i <= values.len(),
            forall|j:int| 0 <= j < i ==> valid_counter(#[trigger] values@[j],j,executed),
        decreases values.len() - i,
    {
        let valid = match values[i] {
            Some(n) => counter_matches(n, i == 0, executed),
            None => true,
        };
        if !valid { return i; }
        i += 1;
    }
    i
}

// Emit earlier successes even if a later required assembly is absent.
pub fn first_missing(counts: &[usize]) -> (index: usize)
    ensures
        index <= counts.len(),
        forall|j:int| 0 <= j < index ==> #[trigger] counts@[j] > 0,
        index < counts.len() ==> counts@[index as int] == 0,
{
    let mut i = 0;
    while i < counts.len()
        invariant
            i <= counts.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] counts@[j] > 0,
        decreases counts.len() - i,
    {
        if counts[i] == 0 { return i; }
        i += 1;
    }
    i
}
/// An explicit attribute wins, including an empty one. Never rewrite the DTD
/// through a node whose position refers to entity replacement text.
#[derive(PartialEq, Eq)]
pub enum Action { Keep, Insert(usize), Reject }

pub fn decide(explicit: bool, root: usize, start: usize, cursor: usize, insert: usize,
          bytes: usize, budget: usize) -> (action: Action)
    ensures
        (action is Keep) == explicit,
        (action is Insert) == (!explicit && root <= start && cursor <= insert && bytes <= budget),
        action is Insert ==> action->Insert_0 + bytes == budget,
        (action is Reject) == (!explicit && (start < root || insert < cursor || budget < bytes)),
{
    if explicit { Action::Keep }
    else if start >= root && insert >= cursor && bytes <= budget { Action::Insert(budget - bytes) }
    else { Action::Reject }
}


pub open spec fn whitespace(b: u8) -> bool { b == 32 || b == 9 || b == 10 || b == 13 }

pub fn retain_text(value:&[u8], cdata:bool, preserve:bool) -> (keep:bool)
    ensures keep == (cdata || preserve || exists|j:int| 0 <= j < value.len()
        && !whitespace(#[trigger] value@[j]))
{
    if cdata || preserve { return true; }
    let mut i = 0;
    while i < value.len()
        invariant i <= value.len(),
            forall|j:int| 0 <= j < i ==> whitespace(#[trigger] value@[j]),
        decreases value.len() - i,
    {
        let b = value[i];
        if b != 32 && b != 9 && b != 10 && b != 13 {
            assert(!whitespace(value@[i as int]));
            return true;
        }
        i += 1;
    }
    false
}

// IDs are interned by ordinal string equality within one file. Method IDs
// instead use exact (assembly, method) pairs across the whole invocation.
pub open spec fn fresh(ids: Seq<Option<usize>>, i:int) -> bool {
    ids[i] is Some && forall|j:int| 0 <= j < i ==> #[trigger] ids[j] != ids[i]
}

pub open spec fn indexed(ids:Seq<Option<usize>>, n:int, positions:Map<usize,usize>) -> bool {
    &&& forall|j:int| 0 <= j < n ==> fresh(ids,j)
    &&& forall|j:int| 0 <= j < n ==>
        positions.contains_pair((#[trigger] ids[j])->Some_0,j as usize)
    &&& forall|key:usize| #[trigger] positions.contains_key(key) ==>
        positions[key] < n && ids[positions[key] as int] == Some(key)
}

// The dictionary must be complete before outcomes are checked. An error
// identifies the first missing ID or the second occurrence of a key.
pub fn index_results(ids:&[Option<usize>]) -> (r: Result<HashMap<usize,usize>,usize>)
    ensures
        r is Ok ==> indexed(ids@, ids.len() as int, r->Ok_0@),
        r is Err ==> r->Err_0 < ids.len() && !fresh(ids@, r->Err_0 as int)
            && forall|j:int| 0 <= j < r->Err_0 ==> fresh(ids@,j),
{
    let mut map = HashMap::<usize,usize>::new();
    let mut i = 0;
    while i < ids.len()
        invariant i <= ids.len(), indexed(ids@, i as int, map@),
        decreases ids.len() - i,
    {
        let key = match ids[i] {
            Some(k) => k,
            None => return Err(i),
        };
        let ghost oldmap = map@;
        if map.insert(key,i).is_some() {
            assert(ids@[oldmap[key] as int] == ids@[i as int]);
            return Err(i);
        }
        assert(fresh(ids@,i as int));
        i += 1;
    }
    Ok(map)
}

pub fn find_result(positions:&HashMap<usize,usize>, key: Option<usize>) -> (r:Option<&usize>)
    ensures
        r is Some <==> key is Some && positions@.contains_key(key->Some_0),
        r is Some ==> *(r->Some_0) == positions@[key->Some_0],
{
    match key {
        None => None,
        Some(id) => positions.get(&id)
    }
}

pub open spec fn includes(ids:Seq<Option<usize>>, n:int, key:usize) -> bool {
    exists|j:int| 0 <= j < n && #[trigger] ids[j] == Some(key)
}

// Ignore unnamed definitions. Each result needs a definition in this file.
pub fn all_defined(results:&[Option<usize>], defs:&[Option<usize>]) -> (ok:bool)
    ensures ok == (forall|j:int| 0 <= j < results.len() ==>
        #[trigger] results@[j] is Some && includes(defs@,defs.len() as int,results@[j]->Some_0))
{
    let mut set = HashSet::<usize>::new();
    let mut i = 0;
    while i < defs.len()
        invariant i <= defs.len(),
            forall|k:usize| #[trigger] set@.contains(k) == includes(defs@,i as int,k),
        decreases defs.len() - i,
    {
        if let Some(k) = defs[i] { set.insert(k); }
        i += 1;
    }
    let mut j = 0;
    while j < results.len()
        invariant j <= results.len(),
            forall|k:usize| #[trigger] set@.contains(k) == includes(defs@,defs.len() as int,k),
            forall|p:int| 0 <= p < j ==> #[trigger] results@[p] is Some
                && includes(defs@,defs.len() as int,results@[p]->Some_0),
        decreases results.len() - j,
    {
        match results[j] {
            Some(k) => if !set.contains(&k) { return false; },
            None => return false,
        }
        j += 1;
    }
    true
}


// Each exact (assembly, short class plus method) has one interned key.
// The second projection is the assembly folded for OrdinalIgnoreCase.
pub open spec fn methods(rows:Seq<(usize,usize)>, n:int, owner:usize) -> Set<usize> {
    Set::new(|k:usize| exists|j:int| 0 <= j < n && #[trigger] rows[j] == (k,owner))
}

pub fn method_count(rows:&[(usize,usize)], owner:usize) -> (count: usize)
    ensures count == methods(rows@,rows.len() as int,owner).len()
{
    let mut seen = HashSet::<usize>::new();
    let mut i = 0;
    assert(seen@ =~= methods(rows@,0,owner));
    while i < rows.len()
        invariant i <= rows.len(), seen@ == methods(rows@,i as int,owner),
        decreases rows.len() - i,
    {
        let (key,assembly) = rows[i];
        if assembly == owner { seen.insert(key); }
        assert(seen@ =~= methods(rows@,i+1,owner));
        i += 1;
    }
    seen.len()
}

pub open spec fn pending(rows:Seq<(Outcome,bool)>, n:nat) -> Seq<usize>
    recommends n <= rows.len()
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let prev = pending(rows,(n-1) as nat);
        if rows[n-1] == (Outcome::Skipped,true) { prev.push((n-1) as usize) }
        else { prev }
    }
}

// Preserve the original result order. A passed row never contributes a
// pending message even if its diagnostic starts with the guard prefix.
pub fn pending_rows(rows:&[(Outcome,bool)]) -> (out:Vec<usize>)
    ensures out@ == pending(rows@,rows.len() as nat)
{
    let mut out = Vec::<usize>::new();
    let mut i = 0;
    while i < rows.len()
        invariant i <= rows.len(), out.len() <= i,
            out@ == pending(rows@,i as nat),
        decreases rows.len() - i,
    {
        if unresolved(rows[i].0,rows[i].1) { out.push(i); }
        assert(out@ == pending(rows@,(i+1) as nat));
        i += 1;
    }
    out
}

// Preserve the unchecked signed Int32 sum used by the historical reader.
// A local validation error still takes precedence over the final verdict.
pub fn accumulate(previous:i32, count:i32) -> (sum:i32)
    ensures sum as int == ((previous as int + count as int + 2147483648) % 4294967296) - 2147483648
{
    let total = previous as i64 + count as i64;
    if total > i32::MAX as i64 {
        (total - 4294967296i64) as i32
    } else if total < i32::MIN as i64 {
        (total + 4294967296i64) as i32
    } else { total as i32 }
}


pub open spec fn total(files:Seq<i32>, n:nat) -> int
    recommends n <= files.len()
    decreases n
{
    if n == 0 { 0 }
    else { ((total(files,(n-1) as nat) + files[n-1] + 2147483648) % 4294967296) - 2147483648 }
}

// Only called once every file has passed the local checks. The deferred
// guard takes precedence over a zero sum, including across files.
pub fn aggregate(files:&[i32], unresolved:usize) -> (answer:(i32,Verdict))
    ensures
        answer.0 as int == total(files@,files.len() as nat),
        (answer.1 is Unresolved) == (unresolved > 0),
        (answer.1 is Empty) == (unresolved == 0 && total(files@,files.len() as nat) == 0),
        (answer.1 is Accept) == (unresolved == 0 && total(files@,files.len() as nat) != 0),
{
    let mut sum = 0i32;
    let mut i = 0;
    while i < files.len()
        invariant i <= files.len(), sum as int == total(files@,i as nat),
        decreases files.len() - i,
    {
        sum = accumulate(sum, files[i]);
        assert(sum as int == total(files@,(i+1) as nat));
        i += 1;
    }
    (sum,finish(unresolved,sum))
}

}
