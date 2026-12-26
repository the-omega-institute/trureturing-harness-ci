//! Production decisions over ordered observations. Parsing and I/O are outside the proof.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

pub fn equal(a: &[u8], b: &[u8]) -> (ok: bool)
    ensures ok == (a@ == b@),
{
    if a.len() != b.len() { return false; }
    let mut i = 0;
    while i < a.len()
        invariant
            i <= a.len(), a.len() == b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] != b[i] { return false; }
        i += 1;
    }
    assert(a@ =~= b@);
    true
}

pub open spec fn allowed_spec(s: Seq<u8>) -> bool {
    s == "HEAD".spec_bytes()
    || s == "HEAD^1".spec_bytes()
}

pub fn allowed(s: &[u8]) -> (yes: bool)
    ensures yes == allowed_spec(s@),
{
    equal(s, "HEAD".as_bytes())
    || equal(s, "HEAD^1".as_bytes())
}

pub open spec fn remote_spec(s: Seq<u8>) -> bool {
    s == "fetch".spec_bytes()
    || s == "ls-remote".spec_bytes()
    || s == "pull".spec_bytes()
}

pub fn remote(s: &[u8]) -> (yes: bool)
    ensures yes == remote_spec(s@),
{
    equal(s, "fetch".as_bytes())
    || equal(s, "ls-remote".as_bytes())
    || equal(s, "pull".as_bytes())
}

pub open spec fn revision_spec(s: Seq<u8>) -> bool {
    s == "branch".spec_bytes()
    || s == "cat-file".spec_bytes()
    || s == "checkout".spec_bytes()
    || s == "diff".spec_bytes()
    || s == "log".spec_bytes()
    || s == "ls-tree".spec_bytes()
    || s == "merge-base".spec_bytes()
    || s == "reset".spec_bytes()
    || s == "rev-parse".spec_bytes()
    || s == "show".spec_bytes()
    || s == "switch".spec_bytes()
}

pub fn revision(s: &[u8]) -> (yes: bool)
    ensures yes == revision_spec(s@),
{
    equal(s, "branch".as_bytes())
    || equal(s, "cat-file".as_bytes())
    || equal(s, "checkout".as_bytes())
    || equal(s, "diff".as_bytes())
    || equal(s, "log".as_bytes())
    || equal(s, "ls-tree".as_bytes())
    || equal(s, "merge-base".as_bytes())
    || equal(s, "reset".as_bytes())
    || equal(s, "rev-parse".as_bytes())
    || equal(s, "show".as_bytes())
    || equal(s, "switch".as_bytes())
}

pub open spec fn api_command_spec(s: Seq<u8>) -> bool {
    s == "api".spec_bytes()
    || s == "issue".spec_bytes()
    || s == "pr".spec_bytes()
    || s == "release".spec_bytes()
    || s == "repo".spec_bytes()
    || s == "run".spec_bytes()
    || s == "search".spec_bytes()
    || s == "workflow".spec_bytes()
}

pub fn api_command(s: &[u8]) -> (yes: bool)
    ensures yes == api_command_spec(s@),
{
    equal(s, "api".as_bytes())
    || equal(s, "issue".as_bytes())
    || equal(s, "pr".as_bytes())
    || equal(s, "release".as_bytes())
    || equal(s, "repo".as_bytes())
    || equal(s, "run".as_bytes())
    || equal(s, "search".as_bytes())
    || equal(s, "workflow".as_bytes())
}

pub open spec fn http_method_spec(s: Seq<u8>) -> bool {
    s == "GetAsync".spec_bytes()
    || s == "GetByteArrayAsync".spec_bytes()
    || s == "GetStreamAsync".spec_bytes()
    || s == "GetStringAsync".spec_bytes()
    || s == "PostAsync".spec_bytes()
    || s == "SendAsync".spec_bytes()
}

pub fn http_method(s: &[u8]) -> (yes: bool)
    ensures yes == http_method_spec(s@),
{
    equal(s, "GetAsync".as_bytes())
    || equal(s, "GetByteArrayAsync".as_bytes())
    || equal(s, "GetStreamAsync".as_bytes())
    || equal(s, "GetStringAsync".as_bytes())
    || equal(s, "PostAsync".as_bytes())
    || equal(s, "SendAsync".as_bytes())
}

pub enum Call { Read, Topology, RunGit, Run, Http, Other }

/// Dispatch before looking up receivers or indexing argument lists.
pub fn classify(method: &[u8], count: usize) -> (kind: Call)
    ensures
        (kind is Read) == (method@ == "ReadRevision".spec_bytes()
                          || method@ == "ReadRevisionFile".spec_bytes()),
        (kind is Topology) == (method@ == "InspectAdmissionTopology".spec_bytes()),
        (kind is RunGit) == (method@ == "RunGit".spec_bytes() && count >= 2),
        (kind is Run) == (method@ == "Run".spec_bytes() && count >= 2),
        (kind is Http) == http_method_spec(method@),
{
    proof {
        reveal_strlit("ReadRevision"); reveal_strlit("ReadRevisionFile");
        reveal_strlit("InspectAdmissionTopology");
        reveal_strlit("RunGit"); reveal_strlit("Run");
        reveal_strlit("GetAsync"); reveal_strlit("GetByteArrayAsync");
        reveal_strlit("GetStreamAsync"); reveal_strlit("GetStringAsync");
        reveal_strlit("PostAsync"); reveal_strlit("SendAsync");
        vstd::string::is_ascii_spec_bytes("ReadRevision");
        vstd::string::is_ascii_spec_bytes("ReadRevisionFile");
        vstd::string::is_ascii_spec_bytes("InspectAdmissionTopology");
        vstd::string::is_ascii_spec_bytes("RunGit"); vstd::string::is_ascii_spec_bytes("Run");
        vstd::string::is_ascii_spec_bytes("GetAsync"); vstd::string::is_ascii_spec_bytes("GetByteArrayAsync");
        vstd::string::is_ascii_spec_bytes("GetStreamAsync"); vstd::string::is_ascii_spec_bytes("GetStringAsync");
        vstd::string::is_ascii_spec_bytes("PostAsync"); vstd::string::is_ascii_spec_bytes("SendAsync");
    }
    if equal(method,"ReadRevision".as_bytes()) || equal(method,"ReadRevisionFile".as_bytes()) {
        Call::Read
    } else if equal(method,"InspectAdmissionTopology".as_bytes()) { Call::Topology }
    else if count >= 2 && equal(method,"RunGit".as_bytes()) { Call::RunGit }
    else if count >= 2 && equal(method,"Run".as_bytes()) { Call::Run }
    else if http_method(method) { Call::Http }
    else { Call::Other }
}

pub fn gateway_read(checkout: bool, value: Option<&[u8]>) -> (bad: bool)
    ensures bad == (checkout && match value { None => true, Some(s) => !allowed_spec(s@) }),
{
    checkout && match value { None => true, Some(s) => !allowed(s) }
}

pub enum Process { Git, Gh, Download, Ignore }

pub fn process(exe: &[u8], checkout: bool, cli: bool, api_url: bool) -> (result: Process)
    ensures
        (result is Git) == (exe@ == "git".spec_bytes() && checkout),
        (result is Gh) == (exe@ == "gh".spec_bytes() && cli),
        (result is Download) == ((exe@ == "curl".spec_bytes() || exe@ == "wget".spec_bytes()) && api_url),
{
    proof {
        reveal_strlit("git"); reveal_strlit("gh"); reveal_strlit("curl"); reveal_strlit("wget");
        vstd::string::is_ascii_spec_bytes("git"); vstd::string::is_ascii_spec_bytes("gh");
        vstd::string::is_ascii_spec_bytes("curl"); vstd::string::is_ascii_spec_bytes("wget");
    }
    if equal(exe, "git".as_bytes()) && checkout { Process::Git }
    else if equal(exe, "gh".as_bytes()) && cli { Process::Gh }
    else if (equal(exe, "curl".as_bytes()) || equal(exe, "wget".as_bytes())) && api_url {
        Process::Download
    }
    else { Process::Ignore }
}

pub open spec fn stop(value: Option<&[u8]>) -> bool {
    match value { Some(s) => s@ == "--".spec_bytes(), None => false }
}

pub open spec fn invalid(value: Option<&[u8]>) -> bool {
    match value {
        None => true,
        Some(s) => (s.len() == 0 || s@[0] != 45) && !allowed_spec(s@),
    }
}

/// An unknown operand before the first option terminator counts as a revision.
pub fn bad_operand(args: &[Option<&[u8]>]) -> (bad: bool)
    ensures bad == (exists|i: int| 0 <= i < args.len()
        && invalid(#[trigger] args@[i]) && (forall|j: int| 0 <= j < i ==> !stop(#[trigger] args@[j]))),
{
    let mut i = 0;
    while i < args.len()
        invariant i <= args.len(),
            forall|j: int| 0 <= j < i ==>
                !stop(#[trigger] args@[j]) && !invalid(args@[j]),
        decreases args.len() - i,
    {
        let current = args[i];
        if let Some(value) = current {
            if equal(value, "--".as_bytes()) {
                assert(stop(args@[i as int]));
                proof { reveal_strlit("--");
                vstd::string::is_ascii_spec_bytes("--"); }
                assert(value@[0] == 45);
                assert forall|k: int| 0 <= k < args.len() && invalid(#[trigger] args@[k])
                    implies !(forall|j: int| 0 <= j < k ==> !stop(#[trigger] args@[j])) by {
                    assert(k > i);
                }
                return false;
            }
            if (value.is_empty() || value[0] != 45) && !allowed(value) {
                assert(invalid(args@[i as int]));
                return true;
            }
        } else {
            assert(invalid(args@[i as int]));
            return true;
        }
        i += 1;
    }
    false
}

pub enum Git { Unknown, Contact, Revision, Ignore }

pub fn git(command: Option<&[u8]>, tail: &[Option<&[u8]>]) -> (g: Git)
    ensures match command {
        None => g is Unknown,
        Some(name) => {
            &&& !(g is Unknown)
            &&& (g is Contact) == remote_spec(name@)
            &&& (g is Revision) == (!remote_spec(name@) && revision_spec(name@) &&
                exists|i: int| 0 <= i < tail.len() && invalid(#[trigger] tail@[i])
                    && (forall|j: int| 0 <= j < i ==> !stop(#[trigger] tail@[j])))
        }
    },
{
    let Some(name) = command else { return Git::Unknown; };
    if remote(name) { Git::Contact }
    else if revision(name) && bad_operand(tail) { Git::Revision }
    else { Git::Ignore }
}

pub fn repository_url(api_host: bool, gitlab: bool, subdomain: bool, api_path: bool) -> (hit: bool)
    ensures hit == (api_host || ((gitlab || subdomain) && api_path)),
{
    api_host || (gitlab || subdomain) && api_path
}

pub fn query(method: &[u8], client: bool, literal: bool, live: bool) -> (hit: bool)
    ensures hit == (client && http_method_spec(method@) && (!literal || live)),
{
    client && http_method(method) && (!literal || live)
}

pub fn github_cli(known: bool, empty: bool, cmd: Option<&[u8]>) -> (hit: bool)
    ensures hit == (known && (empty || match cmd {
        Some(s) => api_command_spec(s@), None => false,
    })),
{
    known && (empty || match cmd { Some(s) => api_command(s), None => false })
}

pub enum Verdict { Count, Location, Detail, Pass }

pub fn verdict(single: bool, count: usize, same_path: bool, same_line: bool, detail: bool)
    -> (v: Verdict)
    ensures
        (v is Count) == (count != (if single { 1usize } else { 0usize })),
        (v is Location) == (single && count == 1 && !(same_path && same_line)),
        (v is Detail) == (single && count == 1 && same_path && same_line && !detail),
        (v is Pass) == ((!single && count == 0)
            || (single && count == 1 && same_path && same_line && detail)),
{
    if count != (if single { 1usize } else { 0usize }) { Verdict::Count }
    else if single && !(same_path && same_line) { Verdict::Location }
    else if single && !detail { Verdict::Detail }
    else { Verdict::Pass }
}

pub enum RawIndent { Strip, Blank, Short, Different }

pub open spec fn compatible_prefix(a: Seq<u8>, b: Seq<u8>) -> bool {
    forall|j:int| 0 <= j < a.len() && j < b.len() ==> #[trigger] a[j] == b[j]
}

/// Compare the original whitespace bytes. A blank line can omit a suffix
/// of the closing indentation. Extra bytes after a full match are content.
pub fn raw_indent(leading: &[u8], closing: &[u8], blank: bool) -> (r: RawIndent)
    ensures
        (r is Different) == !compatible_prefix(leading@, closing@),
        (r is Strip) == (compatible_prefix(leading@, closing@) && leading.len() >= closing.len()),
        (r is Blank) == (compatible_prefix(leading@, closing@) && leading.len() < closing.len() && blank),
        (r is Short) == (compatible_prefix(leading@, closing@) && leading.len() < closing.len() && !blank),
{
    let mut i = 0;
    while i < leading.len() && i < closing.len()
        invariant
            i <= leading.len(), i <= closing.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] leading@[j] == closing@[j],
        decreases leading.len() - i,
    {
        if leading[i] != closing[i] {
            assert(!compatible_prefix(leading@, closing@));
            return RawIndent::Different;
        }
        i += 1;
    }
    if i == closing.len() { RawIndent::Strip }
    else if blank { RawIndent::Blank }
    else { RawIndent::Short }
}

/// C# treats the literal ASCII substitute character as whitespace. Map it
/// before lexing, leaving every other byte (including escapes) in place.
pub fn project_sub(bytes: &mut [u8])
    ensures
        bytes.len() == old(bytes).len(),
        forall|i:int| 0 <= i < bytes.len() ==> #[trigger] bytes@[i] ==
            if old(bytes)@[i] == 26 { 32u8 } else { old(bytes)@[i] },
{
    let mut i = 0;
    while i < bytes.len()
        invariant
            i <= bytes.len(),
            bytes.len() == old(bytes).len(),
            forall|j:int| 0 <= j < i ==> #[trigger] bytes@[j] ==
                if old(bytes)@[j] == 26 { 32u8 } else { old(bytes)@[j] },
            forall|j:int| i <= j < bytes.len() ==> #[trigger] bytes@[j] == old(bytes)@[j],
        decreases bytes.len() - i,
    {
        if bytes[i] == 26 { bytes[i] = 32; }
        i += 1;
    }
}

/// Directive keywords consist of literal lower-case ASCII letters. Scan
/// before projecting any Unicode whitespace or decoding any escapes.
pub fn keyword_prefix(line: &[u8]) -> (end: usize)
    ensures
        end <= line.len(),
        forall|j:int| 0 <= j < end ==> 97 <= #[trigger] line@[j] <= 122,
        end < line.len() ==> !(97 <= line@[end as int] <= 122),
{
    let mut i = 0;
    while i < line.len()
        invariant
            i <= line.len(),
            forall|j:int| 0 <= j < i ==> 97 <= #[trigger] line@[j] <= 122,
        decreases line.len() - i,
    {
        if line[i] < 97 || line[i] > 122 { return i; }
        i += 1;
    }
    i
}

/// A continuation or Unicode escape attached to a keyword prevents the
/// prefix from being a directive. Punctuation can begin an operand directly.
pub fn keyword_boundary(tail: &[u8], continuation: bool) -> (ok: bool)
    ensures ok == (!continuation && !(tail@.len() >= 2 && tail@[0] == 92
        && (tail@[1] == 117 || tail@[1] == 85))),
{
    !continuation && (tail.len() < 2 || tail[0] != 92 || (tail[1] != 117 && tail[1] != 85))
}

/// Find the first line-comment delimiter in a projected directive argument.
pub open spec fn comment_at(arg: Seq<u8>, i: int) -> bool {
    0 <= i && i + 1 < arg.len() && arg[i] == 47 && arg[i+1] == 47
}

pub fn before_comment(arg: &[u8]) -> (end: usize)
    ensures
        end <= arg.len(),
        end < arg.len() ==> comment_at(arg@,end as int),
        forall |j: int| 0 <= j < end ==> !#[trigger] comment_at(arg@,j),
{
    let mut i = 0;
    while i < arg.len()
        invariant
            i <= arg.len(),
            forall |j: int| 0 <= j < i ==> !#[trigger] comment_at(arg@,j),
        decreases arg.len()-i,
    {
        if arg[i] == 47 && i + 1 < arg.len() && arg[i + 1] == 47 { return i; }
        i += 1;
    }
    i
}

/// A generic name on its own supplies an invocation name only. In a
/// qualified name the right component supplies its identifier in either role.
pub fn direct_name(identifier: bool, generic: bool, invocation: bool) -> (use_name: bool)
    ensures use_name == (identifier || (generic && invocation)),
{
    identifier || (invocation && generic)
}

pub enum Alternative { ElseIf, Else, Invalid }

pub fn alternative(word: &[u8]) -> (kind: Alternative)
    ensures
        (kind is ElseIf) == (word@ == "elif".spec_bytes()),
        (kind is Else) == (word@ == "else".spec_bytes()),
        (kind is Invalid) == (word@ != "else".spec_bytes() && word@ != "elif".spec_bytes()),
{
    proof {
        reveal_strlit("elif"); reveal_strlit("else");
        vstd::string::is_ascii_spec_bytes("elif"); vstd::string::is_ascii_spec_bytes("else");
        assert("elif".spec_bytes()[2] != "else".spec_bytes()[2]);
    }
    if equal(word,"elif".as_bytes()) { Alternative::ElseIf }
    else if equal(word,"else".as_bytes()) { Alternative::Else }
    else { Alternative::Invalid }
}

/// A closing directive cannot consume a region opened outside its current arm.
pub fn region_depth(depth: usize, floor: usize, opening: bool) -> (next: Option<usize>)
    ensures
        next.is_none() == (if opening { depth == usize::MAX } else { depth <= floor }),
        match next {
            Some(n) => if opening { n == depth + 1 } else { n == depth - 1 },
            None => true,
        },
{
    if opening {
        if depth == usize::MAX { None } else { Some(depth + 1) }
    } else if depth <= floor { None } else { Some(depth - 1) }
}

/// Disabled text has no lexical shields. In a live arm a comment or
/// literal can own the line-leading hash.
pub fn directive_visible(active: bool, in_text: bool) -> (visible: bool)
    ensures visible == (!active || !in_text),
{
    !(active && in_text)
}

/// Select at most one arm, and never activate a child of an inactive arm.
pub fn select_arm(parent: bool, taken: bool, matches: bool) -> (active: bool)
    ensures
        active == (parent && !taken && matches),
        taken ==> !active,
        !parent ==> !active,
{
    if taken { false } else { parent && matches }
}

/// Each arm must balance its own regions. Only endif may follow a final else.
pub fn boundary(regions: usize, had_else: bool, closing: bool, elif: bool, empty: bool) -> (ok: bool)
    ensures ok == (regions == 0 && (closing || !had_else) && (elif || empty)),
{
    regions == 0 && (empty || elif) && !(had_else && !closing)
}

/// A definition or removal requires a single identifier. Conditional
/// expressions may use the full expression grammar.
pub fn valid_argument(complete: bool, symbol: bool, identifier: bool) -> (ok: bool)
    ensures ok == (complete && (!symbol || identifier)),
{
    complete && (identifier || !symbol)
}

pub fn symbol_position(offset: usize, first_token: usize) -> (ok: bool)
    ensures ok == (offset < first_token),
{
    offset < first_token
}

/// Directives and their standalone hash tokens are trivia in expressions.
pub fn value_child(named: bool, receiver: bool, extra: bool, directive: bool) -> (ok: bool)
    ensures ok == ((named || receiver) && !extra && !directive),
{
    !extra && !directive && (named || receiver)
}

/// C# evaluates the decoded identifier before consulting the symbol table.
pub fn condition_value(value: &[u8], defined: bool) -> (enabled: bool)
    ensures enabled == (value@ == "true".spec_bytes()
        || (value@ != "false".spec_bytes() && defined)),
{
    equal(value, "true".as_bytes()) || (defined && !equal(value, "false".as_bytes()))
}

pub enum SymbolChange { Define, Undefine, Ignore }

/// Syntax is checked in both arms. Only the active arm can change a symbol.
pub fn symbol_change(active: bool, define: bool) -> (change: SymbolChange)
    ensures
        (change is Ignore) == !active,
        (change is Define) == (active && define),
        (change is Undefine) == (active && !define),
{
    if !active { SymbolChange::Ignore }
    else if define { SymbolChange::Define }
    else { SymbolChange::Undefine }
}

/// A file directive is inert in excluded text. The selected file uses
/// regular source parsing, which rejects an active file directive.
pub fn excluded_file_directive(tail: &[u8], active: bool) -> (ignore: bool)
    ensures ignore == (!active && tail@.len() > 0 && tail@[0] == 58),
{
    !tail.is_empty() && tail[0] == 58 && !active
}

/// Recognized non-structural directives have no effect in excluded text.
pub fn passive_directive(word: &[u8]) -> (known: bool)
    ensures known == (
        word@ == "error".spec_bytes() || word@ == "warning".spec_bytes()
        || word@ == "line".spec_bytes() || word@ == "nullable".spec_bytes()
        || word@ == "pragma".spec_bytes() || word@ == "r".spec_bytes()
        || word@ == "load".spec_bytes()),
{
    equal(word, "error".as_bytes()) || equal(word, "warning".as_bytes())
    || equal(word, "line".as_bytes()) || equal(word, "nullable".as_bytes())
    || equal(word, "pragma".as_bytes()) || equal(word, "r".as_bytes())
    || equal(word, "load".as_bytes())
}

fn in_range(code: u32, lower: u32, upper: u32) -> (inside: bool)
    ensures inside == (lower <= code <= upper),
{
    lower <= code && code <= upper
}

/// Roslyn classifies one UTF-16 code unit at a time. The two category
/// inputs cover Unicode letters (including Nl) and the additional parts
/// Nd, Mn, Mc, Pc and Cf. ASCII eligibility is independent of those inputs.
pub fn identifier_unit(code: u32, first: bool, letter: bool, part: bool) -> (ok: bool)
    ensures ok == (
        code == 95 || 65 <= code <= 90 || 97 <= code <= 122
        || (!first && 48 <= code <= 57)
        || (128 <= code <= 0xffff && !(0xd800 <= code <= 0xdfff)
            && (letter || (!first && part)))),
{
    if code < 128 {
        code == 95 || in_range(code, 65, 90) || in_range(code, 97, 122)
            || (!first && in_range(code, 48, 57))
    } else {
        code <= 0xffff && !in_range(code, 0xd800, 0xdfff)
            && (letter || (part && !first))
    }
}

/// A literal U+FEFF between directive tokens is whitespace. A run inside
/// a name stays attached to it. Escaped characters never enter this path.
pub fn format_separator(feff: bool, directive: bool, after_part: bool, adjacent_space: bool)
    -> (space: bool)
    ensures space == (feff && !(directive && after_part && !adjacent_space)),
{
    feff && (!directive || !after_part || adjacent_space)
}

/// Keep each projected character's UTF-8 width in the parser input.
pub fn format_mask(width: usize, separator: bool) -> (mask: &'static str)
    ensures
        2 <= width <= 4 ==> mask.spec_bytes().len() == width,
        forall|i: int| 0 <= i < mask.spec_bytes().len() ==>
            #[trigger] mask.spec_bytes()[i] == (if separator && width == 3 { 32u8 } else { 95u8 }),
{
    proof {
        reveal_strlit("__"); reveal_strlit("___"); reveal_strlit("____"); reveal_strlit("   ");
        vstd::string::is_ascii_spec_bytes("__");
        vstd::string::is_ascii_spec_bytes("___");
        vstd::string::is_ascii_spec_bytes("____");
        vstd::string::is_ascii_spec_bytes("   ");
    }
    match width {
        2 => "__",
        3 if separator => "   ",
        3 => "___",
        _ => "____",
    }
}
} // verus!
