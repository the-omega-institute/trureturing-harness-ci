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

pub fn use_source_project(capability: bool, project: bool, engine: bool) -> (full: bool)
    ensures full == (project && (!capability || engine)),
{
    project && (!capability || engine)
}

pub fn completed(build_fixture: bool, exit: i32) -> (ok: bool)
    ensures ok == (exit == 0 || (build_fixture && exit == 1)),
{
    exit == 0 || (build_fixture && exit == 1)
}

pub fn proof_name(argc: usize, command: &[u8], name: &[u8],
    verb: &[u8], capability: &[u8], banned: &[u8]) -> (accepted: bool)
    ensures accepted == (argc == 2 && command@ == verb@
        && (name@ == capability@ || name@ == banned@)),
{
    argc == 2 && same_bytes(command, verb)
        && (same_bytes(name, capability) || same_bytes(name, banned))
}

// The caller truncates only once. A preceding inventory or arbitrary
// prefix, including an unterminated line, remains intact.
pub fn launcher_prefix(bytes: &[u8], inventory: &[u8]) -> (n: Option<usize>)
    ensures
        n.is_some() <==> (inventory.len() <= bytes.len()
            && bytes@.skip(bytes.len() - inventory.len()) == inventory@),
        n.is_some() ==> n.unwrap() + inventory.len() == bytes.len(),
{
    if inventory.len() > bytes.len() { return None; }
    let start = bytes.len() - inventory.len();
    let mut i = 0;
    while i < inventory.len()
        invariant
            i <= inventory.len(),
            start + inventory.len() == bytes.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] inventory@[j] == bytes@[start + j],
        decreases inventory.len() - i,
    {
        if bytes[start + i] != inventory[i] {
            assert(bytes@.skip(start as int)[i as int] != inventory@[i as int]);
            return None;
        }
        i += 1;
    }
    assert(bytes@.skip(start as int) =~= inventory@);
    Some(start)
}

// All visible stdout belongs to the forwarder when the muxer's stdout
// goes elsewhere. In particular, an identical list is still a prefix.
pub fn visible_prefix(bytes: &[u8], inventory: &[u8], redirected: bool) -> (n: Option<usize>)
    ensures
        redirected ==> n == Some(bytes.len()),
        !redirected ==> (n.is_some() <==> (inventory.len() <= bytes.len()
            && bytes@.skip(bytes.len() - inventory.len()) == inventory@)),
        !redirected && n.is_some() ==> n.unwrap() + inventory.len() == bytes.len(),
{
    if redirected { Some(bytes.len()) } else { launcher_prefix(bytes, inventory) }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum OutputRoute {
    Visible,
    Stderr,
    Redirected,
    Unwritable,
    Full,
    #[default]
    Unknown,
}

// Unknown routing or unresolved policy cannot justify a compiler observation.
pub fn launch_observed(route: OutputRoute, settings: bool) -> (known: bool)
    ensures known == (settings && !(route is Unknown)),
{
    settings && !matches!(route, OutputRoute::Unknown)
}

// The private trace must match the installation and the selected pipe
// before this decision. Without an observed interval require the suffix.
pub fn retire_copy(copies: usize, observed: bool, suffix: bool) -> (remove: bool)
    ensures
        remove == (copies == 1 && (observed || suffix)),
        copies != 1 ==> !remove,
{
    copies == 1 && (observed || suffix)
}

// An exit stop seals the image but does not report the final wait status.
pub fn pending_muxer_exit(recipient: bool, exit_stop: bool, terminal: bool) -> (pending: bool)
    ensures
        pending == (recipient && exit_stop && !terminal),
        recipient && exit_stop && !pending ==> terminal,
{
    recipient && exit_stop && !terminal
}

// A forwarded target must have an observed directory matching the project.
// A direct launch inherits the current_dir supplied by the caller.
pub fn project_bound(forwarded: bool, observed: bool, same: bool) -> (bound: bool)
    ensures
        bound == (!forwarded || (observed && same)),
        bound && forwarded ==> observed && same,
{
    !forwarded || (observed && same)
}

// A relay is accounted for only on the path to the unique recipient.
// Terminal success is required even when the relay's parent returned zero.
pub fn relays_complete(relays: usize, ancestors: usize, successful: bool) -> (complete: bool)
    ensures complete == (relays == ancestors && successful),
{
    relays == ancestors && successful
}

// Only a known helper can be classified from an exit stop alone.
pub fn launch_child_complete(recipient: bool, uncertain: bool, exit_stop: bool, terminal: bool) -> (complete: bool)
    ensures
        complete == (!uncertain && (terminal || (!recipient && exit_stop))),
        complete && recipient ==> terminal,
        uncertain || (!terminal && !exit_stop) ==> !complete,
{
    !uncertain && (terminal || (!recipient && exit_stop))
}

// Cleanup can collect late statuses, but cannot reverse an incomplete close.
pub fn launch_complete(incomplete_at_close: bool, classified: bool) -> (complete: bool)
    ensures
        complete == (!incomplete_at_close && classified),
        incomplete_at_close ==> !complete,
{
    !incomplete_at_close && classified
}

// Count recipients of this request, independently of sibling commands.
// A missing observation must not turn two possible recipients into one.
pub fn waiting_muxer(requests: usize, complete: bool, identified: bool, succeeded: bool,
    out: OutputRoute, err: OutputRoute, settings: bool) -> (accept: bool)
    ensures accept == (requests == 1 && complete && identified && succeeded && settings
        && !(out is Unknown) && !(err is Unknown)),
{
    requests == 1 && complete && identified && succeeded
        && launch_observed(out, settings) && launch_observed(err, settings)
}

// Only an identified, successful muxer can turn a failed waiting
// launcher into an outer failure after the compiler work.
pub fn stop_at_launcher(launcher_ok: bool, waiting_muxer_confirmed: bool) -> (stop: bool)
    ensures stop == (!launcher_ok && !waiting_muxer_confirmed),
{
    !launcher_ok && !waiting_muxer_confirmed
}

// The observation and the candidate are half-open byte intervals.
pub open spec fn contains_byte(start: usize, end: usize, offset: int) -> bool {
    start <= offset < end
}

pub fn inventory_contained(start: usize, end: usize, a: usize, b: usize) -> (accept: bool)
    ensures
        accept == (start <= a && a < b && b <= end),
        accept ==> b - a <= end - start,
        accept ==> forall|i: int| #[trigger] contains_byte(a, b, i) ==> contains_byte(start, end, i),
{
    start <= a && a < b && b <= end
}

// A failed identity check cannot authorize a launch. Its private traces
// can account for an inventory only on one compatible captured pipe.
pub fn inventory_pipe(route: OutputRoute, probes: usize, out: usize, err: usize) -> (pipe: OutputRoute)
    ensures
        pipe is Visible <==> probes > 0 && probes == out && err == 0
            && (route is Visible || route is Unknown),
        pipe is Stderr <==> probes > 0 && probes == err && out == 0
            && (route is Stderr || route is Unknown),
        pipe is Visible || pipe is Stderr || pipe is Unknown,
{
    if probes > 0 && probes == out && err == 0 && matches!(route, OutputRoute::Visible | OutputRoute::Unknown) {
        OutputRoute::Visible
    } else if probes > 0 && probes == err && out == 0 && matches!(route, OutputRoute::Stderr | OutputRoute::Unknown) {
        OutputRoute::Stderr
    } else {
        OutputRoute::Unknown
    }
}

#[derive(Clone, Copy)]
pub enum PathSearch { Launcher, Sdk }

// The initial exec treats an empty PATH component as the current directory.
// The subsequent SDK search already considered the project separately.
pub fn search_entry(search: PathSearch, empty: bool) -> (include: bool)
    ensures include == (!empty || search is Launcher),
{
    !empty || matches!(search, PathSearch::Launcher)
}

pub fn output_denied(route: OutputRoute, has_output: bool) -> (denied: bool)
    ensures denied == (route is Unwritable && has_output),
{
    matches!(route, OutputRoute::Unwritable) && has_output
}

// The two target descriptors can independently select either captured pipe.
pub fn pipe_route(stdout: bool, stderr: bool) -> (route: OutputRoute)
    ensures
        route is Visible <==> stdout && !stderr,
        route is Stderr <==> stderr && !stdout,
        route is Redirected <==> !stdout && !stderr,
        route is Unknown <==> stdout && stderr,
{
    match (stdout, stderr) {
        (true, false) => OutputRoute::Visible,
        (false, true) => OutputRoute::Stderr,
        (false, false) => OutputRoute::Redirected,
        (true, true) => OutputRoute::Unknown,
    }
}

pub enum SdkLocation { Host, Project, Search }

pub fn sdk_location(host: bool, local: bool) -> (location: SdkLocation)
    ensures
        location is Host <==> host,
        location is Project <==> !host && local,
        location is Search <==> !host && !local,
{
    if host { SdkLocation::Host }
    else if local { SdkLocation::Project }
    else { SdkLocation::Search }
}

pub enum InputAction { ForwardFailure, ReadSource, Restore }

pub fn after_launch(launched: bool, capability: bool) -> (action: InputAction)
    ensures
        action is ForwardFailure <==> !launched,
        action is ReadSource <==> launched && !capability,
        action is Restore <==> launched && capability,
{
    if !launched { InputAction::ForwardFailure }
    else if capability { InputAction::Restore }
    else { InputAction::ReadSource }
}

fn prefix<const N: usize>(data: &[u8], mark: &[u8; N]) -> (matches: bool)
    ensures matches == (N <= data.len() && data@.take(N as int) == mark@),
{
    if data.len() < N { return false; }
    let mut i = 0;
    while i < N
        invariant
            i <= N, N <= data.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] data@[j] == mark@[j],
        decreases N - i,
    {
        if data[i] != mark[i] { return false; }
        i += 1;
    }
    assert(data@.take(N as int) =~= mark@);
    true
}

pub enum Encoding { Utf8, Utf8Bom, Utf16Le, Utf16Be, Utf32Le, Utf32Be }

// The UTF-32 LE signature begins with the complete UTF-16 LE signature.
pub fn encoding(data: &[u8]) -> (enc: Encoding)
    ensures
        enc is Utf32Le <==> data.len() >= 4 && data@.take(4) == seq![255u8,254u8,0u8,0u8],
        enc is Utf32Be <==> data.len() >= 4 && data@.take(4) == seq![0u8,0u8,254u8,255u8],
        enc is Utf16Le <==> !(enc is Utf32Le) && data.len() >= 2 && data@.take(2) == seq![255u8,254u8],
        enc is Utf16Be <==> data.len() >= 2 && data@.take(2) == seq![254u8,255u8],
        enc is Utf8Bom <==> data.len() >= 3 && data@.take(3) == seq![239u8,187u8,191u8],
{
    if prefix(data, &[255,254,0,0]) { Encoding::Utf32Le }
    else if prefix(data, &[0,0,254,255]) { Encoding::Utf32Be }
    else if prefix(data, &[255,254]) { Encoding::Utf16Le }
    else if prefix(data, &[254,255]) { Encoding::Utf16Be }
    else if prefix(data, &[239,187,191]) { Encoding::Utf8Bom }
    else { Encoding::Utf8 }
}

}
