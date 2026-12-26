//! Production decisions over ordered observations. Parsing and I/O are outside the proof.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

/// Project XML is a second assertion only after DLL reference equality.
pub(crate) fn requires_project(references_match: bool, paired: bool) -> (read: bool)
    ensures read == (references_match && paired),
{
    references_match && paired
}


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

/// Only a PE reader may see the optional user string stream. All retained
/// streams appear exactly once, in the same order in either input layout.
pub(crate) fn metadata_stream(pe: bool, count: usize, slot: usize, name: &[u8])
    -> (retain: Option<bool>)
    ensures
        retain == Some(true) <==> (
            (count == 4 || (pe && count == 5)) && (
                (slot == 0 && (name@ == "#~".spec_bytes() || name@ == "#-".spec_bytes()))
                || (slot == 1 && name@ == "#Strings".spec_bytes())
                || (slot + 2 == count && name@ == "#GUID".spec_bytes())
                || (slot + 1 == count && name@ == "#Blob".spec_bytes())
            )
        ),
        retain == Some(false) <==> (
            pe && count == 5 && slot == 2 && name@ == "#US".spec_bytes()
        ),
{
    if count != 4 && !(pe && count == 5) { return None; }
    if slot == 2 && count == 5 {
        return if equal(name, "#US".as_bytes()) { Some(false) } else { None };
    }
    let ok = if slot == 0 {
        equal(name, "#~".as_bytes()) || equal(name, "#-".as_bytes())
    } else if slot == 1 {
        equal(name, "#Strings".as_bytes())
    } else if slot == count - 2 {
        equal(name, "#GUID".as_bytes())
    } else {
        slot == count - 1 && equal(name, "#Blob".as_bytes())
    };
    if ok { Some(true) } else { None }
}

/// Every stream immediately follows the preceding extent, including the
/// directory. Reject overlap, gaps, incomplete words and lengths past EOF.
pub(crate) fn metadata_end(next: usize, start: usize, size: usize, limit: usize)
    -> (end: Option<usize>)
    ensures
        end.is_some() == (start == next && size > 0 && size % 4 == 0 && start + size <= limit),
        end matches Some(n) ==> n == start + size && next < n <= limit,
{
    if start != next || size == 0 || !size.is_multiple_of(4) || start > limit || size > limit - start {
        None
    } else {
        Some(start + size)
    }
}

/// Only the exact shared framework names and the ordinal System. prefix are exempt.
pub open spec fn non_platform_name(name: &str) -> bool {
    let bytes = name.spec_bytes();
    let prefix = "System.".spec_bytes();
    &&& bytes != "System".spec_bytes()
    &&& bytes != "mscorlib".spec_bytes()
    &&& bytes != "netstandard".spec_bytes()
    &&& bytes != "Microsoft.CSharp".spec_bytes()
    &&& bytes != "Microsoft.Win32.Primitives".spec_bytes()
    &&& !(prefix.len() <= bytes.len() && (forall|j: int| 0 <= j < prefix.len()
        ==> bytes[j] == #[trigger] prefix[j]))
}

fn keep_dependency(name: &str) -> (keep: bool)
    ensures keep == non_platform_name(name),
{
    let bytes = name.as_bytes();
    !(equal(bytes, "System".as_bytes())
        || equal(bytes, "mscorlib".as_bytes())
        || equal(bytes, "netstandard".as_bytes())
        || equal(bytes, "Microsoft.CSharp".as_bytes())
        || equal(bytes, "Microsoft.Win32.Primitives".as_bytes())
        || matches_at(bytes, "System.".as_bytes(), 0))
}

/// Preserve each occurrence before the caller sorts in UTF-16 ordinal order.
pub fn non_platform<'a>(names: &[&'a str]) -> (kept: Vec<&'a str>)
    ensures kept@ == names@.filter(|s: &str| non_platform_name(s)),
{
    let mut kept = Vec::new();
    let mut i = 0;
    while i < names.len()
        invariant
            i <= names.len(),
            kept@ == names@.take(i as int).filter(|s: &str| non_platform_name(s)),
        decreases names.len() - i,
    {
        let name = names[i];
        proof {
            let prefix = names@.take(i as int);
            assert(names@.take(i + 1) =~= prefix.push(name));
            prefix.lemma_filter_push(name, |s: &str| non_platform_name(s));
        }
        if keep_dependency(name) { kept.push(name); }
        i += 1;
    }
    assert(names@.take(i as int) =~= names@);
    kept
}

/// Compare ordered names or paths without dropping duplicates, including a missing tail.
pub fn difference(expected: &[&[u8]], actual: &[&[u8]]) -> (mismatch: Option<usize>)
    ensures
        mismatch.is_none() == (expected@ == actual@),
        match mismatch {
            None => true,
            Some(i) => {
                &&& i <= expected.len() && i <= actual.len()
                &&& forall|j: int| 0 <= j < i ==> #[trigger] expected@[j] == actual@[j]
                &&& (i == expected.len() || i == actual.len()
                    || expected@[i as int] != actual@[i as int])
            },
        },
{
    let mut i = 0;
    while i < expected.len() && i < actual.len()
        invariant
            i <= expected.len(), i <= actual.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] expected@[j] == actual@[j],
        decreases expected.len() - i,
    {
        if !equal(expected[i], actual[i]) { return Some(i); }
        assert(expected@[i as int] == actual@[i as int]);
        i += 1;
    }
    if expected.len() != actual.len() { return Some(i); }
    assert(expected@ =~= actual@);
    None
}

/// First violated assertion, in source order, including empty surfaces.
pub fn first_failure(checks: &[bool]) -> (failure: Option<usize>)
    ensures
        failure.is_none() == (forall|j: int| 0 <= j < checks.len() ==> #[trigger] checks@[j]),
        match failure {
            None => true,
            Some(i) => i < checks.len() && !checks@[i as int]
                && forall|j: int| 0 <= j < i ==> #[trigger] checks@[j],
        },
{
    let mut i = 0;
    while i < checks.len()
        invariant
            i <= checks.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] checks@[j],
        decreases checks.len() - i,
    {
        if !checks[i] { return Some(i); }
        i += 1;
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub enum Scan { Hang, Budget, Bridge, Workflow }

pub fn selected(scan: Scan, cs: bool, tools: bool, tests: bool, support: bool,
    runner: bool, build_output: bool) -> (take: bool)
    ensures take == (cs && match scan {
        Scan::Hang => tests && !runner,
        Scan::Budget => tools && !build_output,
        Scan::Bridge => tests || support,
        Scan::Workflow => true,
    }),
{
    if !cs { return false; }
    match scan {
        Scan::Hang => tests && !runner,
        Scan::Budget => tools && !build_output,
        Scan::Bridge => tests || support,
        Scan::Workflow => true,
    }
}

pub fn unrouted(triples: usize, guard: bool, detection: bool) -> (hit: bool)
    ensures hit == (triples % 2 == 0 && (guard || detection)),
{
    if triples % 2 == 1 { return false; }
    guard || detection
}

pub fn real_workflow(root: bool, path_before_semicolon: bool) -> (hit: bool)
    ensures hit == (root && path_before_semicolon),
{
    root && path_before_semicolon
}

pub fn workflow_reference(path: bool, components: bool) -> (hit: bool)
    ensures hit == (path || components),
{
    path || components
}

pub fn solution_line(project: bool, truth: bool) -> (hit: bool)
    ensures hit == (project && truth),
{
    project && truth
}

/// Form the input to single() from the actual method table. A method name
/// or prefix cannot select a different test with a similar identifier.
pub fn matching_ids(keys: &[&str], id: &str) -> (matches: Vec<bool>)
    ensures
        matches.len() == keys.len(),
        forall|i: int| 0 <= i < keys.len() ==>
            #[trigger] matches@[i] == (keys@[i].spec_bytes() == id.spec_bytes()),
{
    let mut matches = Vec::new();
    let mut i = 0usize;
    while i < keys.len()
        invariant i <= keys.len(), matches.len() == i,
            forall|j: int| 0 <= j < i ==>
                #[trigger] matches@[j] == (keys@[j].spec_bytes() == id.spec_bytes()),
        decreases keys.len() - i,
    {
        matches.push(equal(keys[i].as_bytes(), id.as_bytes()));
        i += 1;
    }
    matches
}

/// Saturate at two matches. The exact count is used only for diagnostics.
#[derive(Debug, PartialEq, Eq)]
pub enum Cardinality { Empty, One(usize), Multiple }

pub open spec fn unique(matches: &[bool], i: int) -> bool {
    &&& 0 <= i < matches.len()
    &&& matches@[i]
    &&& forall|j: int| 0 <= j < matches.len() && #[trigger] matches@[j] ==> i == j
}

pub fn single(matches: &[bool]) -> (result: Cardinality)
    ensures
        (result == Cardinality::Empty) == (
            forall|j: int| 0 <= j < matches.len() ==> !(#[trigger] matches@[j])),
        forall|i: usize| (result == Cardinality::One(i)) == #[trigger] unique(matches, i as int),
{
    let mut found: Option<usize> = None;
    let mut i = 0;
    while i < matches.len()
        invariant
            i <= matches.len(),
            match found {
                None => forall|j: int| 0 <= j < i ==> !(#[trigger] matches@[j]),
                Some(k) => k < i && matches@[k as int]
                    && forall|j: int| 0 <= j < i && #[trigger] matches@[j] ==> j == k,
            },
        decreases matches.len() - i,
    {
        if matches[i] {
            if let Some(_prior) = found {
                assert forall|j: usize| !#[trigger] unique(matches, j as int) by {
                    if unique(matches, j as int) {
                        assert(j == i);
                        assert(j == _prior);
                    }
                }
                return Cardinality::Multiple;
            }
            found = Some(i);
        }
        i += 1;
    }
    match found {
        Some(k) => {
            assert(unique(matches, k as int));
            Cardinality::One(k)
        },
        None => Cardinality::Empty,
    }
}

pub open spec fn at(text: &[u8], needle: &[u8], start: int) -> bool {
    &&& 0 <= start && start + needle.len() <= text.len()
    &&& forall|j: int| 0 <= j < needle.len() ==> text@[start + j] == #[trigger] needle@[j]
}

fn matches_at(text: &[u8], needle: &[u8], start: usize) -> (ok: bool)
    ensures ok == at(text, needle, start as int),
{
    if start > text.len() || needle.len() > text.len() - start { return false; }
    let mut j = 0;
    while j < needle.len()
        invariant
            j <= needle.len(), start + needle.len() <= text.len(),
            forall|k: int| 0 <= k < j ==> text@[start + k] == #[trigger] needle@[k],
        decreases needle.len() - j,
    {
        if text[start + j] != needle[j] { return false; }
        j += 1;
    }
    true
}

pub open spec fn occurrences(text: &[u8], needle: &[u8], pos: nat) -> nat
    decreases text.len() - pos,
{
    if pos >= text.len() || needle.len() == 0 { 0 }
    else if at(text, needle, pos as int) {
        1 + occurrences(text, needle, pos + needle.len() as nat)
    } else {
        occurrences(text, needle, pos + 1)
    }
}

/// Count non-overlapping occurrences exactly, including adjacent matches.
pub fn count(text: &[u8], needle: &[u8]) -> (total: usize)
    ensures total == occurrences(text, needle, 0),
{
    if needle.is_empty() { return 0; }
    let mut pos = 0;
    let mut n = 0;
    while pos < text.len()
        invariant
            n <= pos <= text.len(), needle.len() > 0,
            n + occurrences(text, needle, pos as nat) == occurrences(text, needle, 0),
        decreases text.len() - pos,
    {
        reveal_with_fuel(occurrences, 2);
        if matches_at(text, needle, pos) {
            n += 1;
            pos += needle.len();
        } else {
            pos += 1;
        }
    }
    n
}

pub open spec fn closing(text: &[u8], pos: nat, depth: nat) -> nat
    decreases text.len() - pos,
{
    if pos >= text.len() || (text@[pos as int] == 41 && depth == 0) { pos }
    else if text@[pos as int] == 40 { closing(text, pos + 1, depth + 1) }
    else if text@[pos as int] == 41 { closing(text, pos + 1, (depth - 1) as nat) }
    else { closing(text, pos + 1, depth) }
}

/// A call ends at the first unmatched closing parenthesis or end of file.
pub fn argument_end(text: &[u8]) -> (end: usize)
    ensures end == closing(text, 0, 0),
        end <= text.len(), end < text.len() ==> text@[end as int] == 41,
{
    let mut pos = 0;
    let mut depth = 0usize;
    while pos < text.len()
        invariant
            depth <= pos <= text.len(),
            closing(text, pos as nat, depth as nat) == closing(text, 0, 0),
        decreases text.len() - pos,
    {
        reveal_with_fuel(closing, 2);
        if text[pos] == 40 {
            depth += 1;
        } else if text[pos] == 41 {
            if depth == 0 { return pos; }
            depth -= 1;
        }
        pos += 1;
    }
    pos
}

/// A qualified element is eligible. A qualified Include is not an unqualified attribute.
pub fn reference<'a>(element: bool, local: &[u8], target: &[u8], include: Option<&'a str>)
    -> (value: Option<&'a str>)
    ensures value == (if element && local@ == target@ { include } else { None }),
{
    if element && equal(local, target) { include } else { None }
}

pub fn clean(count: usize) -> (pass: bool)
    ensures pass == (count == 0),
{
    count == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding { Utf8, Utf16Le, Utf16Be, Utf32Le, Utf32Be }

/// Return the physical encoding and the number of BOM bytes to skip.
/// The UTF-32LE BOM and opening markup both overlap UTF-16LE prefixes.
pub fn detect(raw: &[u8], xml: bool) -> (result: (Encoding, usize))
    ensures
        result.1 <= raw.len(),
        result == (
            if at(raw, &[0xff, 0xfe, 0, 0], 0) { (Encoding::Utf32Le, 4usize) }
            else if at(raw, &[0, 0, 0xfe, 0xff], 0) { (Encoding::Utf32Be, 4usize) }
            else if at(raw, &[0xff, 0xfe], 0) { (Encoding::Utf16Le, 2usize) }
            else if at(raw, &[0xfe, 0xff], 0) { (Encoding::Utf16Be, 2usize) }
            else if at(raw, &[0xef, 0xbb, 0xbf], 0) { (Encoding::Utf8, 3usize) }
            else if xml && at(raw, &[0x3c, 0, 0, 0], 0) { (Encoding::Utf32Le, 0usize) }
            else if xml && at(raw, &[0, 0, 0, 0x3c], 0) { (Encoding::Utf32Be, 0usize) }
            else if xml && at(raw, &[0x3c, 0], 0) { (Encoding::Utf16Le, 0usize) }
            else if xml && at(raw, &[0, 0x3c], 0) { (Encoding::Utf16Be, 0usize) }
            else { (Encoding::Utf8, 0usize) }
        ),
{
    if raw.len() < 2 { return (Encoding::Utf8, 0); }
    match (raw[0], raw[1]) {
        (0xff, 0xfe) if raw.len() >= 4 && raw[2] == 0 && raw[3] == 0 => (Encoding::Utf32Le, 4),
        (0, 0) if raw.len() >= 4 && raw[2] == 0xfe && raw[3] == 0xff => (Encoding::Utf32Be, 4),
        (0xff, 0xfe) => (Encoding::Utf16Le, 2),
        (0xfe, 0xff) => (Encoding::Utf16Be, 2),
        (0xef, 0xbb) if raw.len() >= 3 && raw[2] == 0xbf => (Encoding::Utf8, 3),
        (0x3c, 0) if xml && raw.len() >= 4 && raw[2] == 0 && raw[3] == 0 => (Encoding::Utf32Le, 0),
        (0, 0) if xml && raw.len() >= 4 && raw[2] == 0 && raw[3] == 0x3c => (Encoding::Utf32Be, 0),
        (0x3c, 0) if xml => (Encoding::Utf16Le, 0),
        (0, 0x3c) if xml => (Encoding::Utf16Be, 0),
        _ => (Encoding::Utf8, 0),
    }
}

/// XmlCharType.AttrValue on a single UTF-16 code unit. Declaration fields
/// are scanned literally: references and the other quote are not data.
pub fn xml_attribute_unit(u: u16) -> (ok: bool)
    ensures ok == ((0x20 <= u && u <= 0x21) || (0x23 <= u && u <= 0x25)
        || (0x28 <= u && u <= 0x3b) || u == 0x3d || (0x3f <= u && u <= 0xd7ff)
        || (0xe000 <= u && u <= 0xfffd)),
{
    if u < 32 || matches!(u, 34 | 38 | 39 | 60 | 62) { return false; }
    if u < 0xd800 { return true; }
    if u <= 0xdfff { return false; }
    u <= 0xfffd
}

/// The temporary stream decoder promotes each byte to one code unit.
/// Its UTF-8 byte count adds one byte per non-ASCII unit on resumption.
pub open spec fn promoted_extra(header: &[u8], n: nat) -> nat
    decreases n,
{
    if n == 0 { 0 } else {
        promoted_extra(header, (n - 1) as nat)
            + (if header@[n - 1] >= 128 { 1nat } else { 0nat })
    }
}

pub fn xml_resume_extra(header: &[u8]) -> (extra: usize)
    ensures extra == promoted_extra(header, header.len() as nat), extra <= header.len(),
{
    let mut i = 0;
    let mut n = 0;
    while i < header.len()
        invariant
            i <= header.len(), n <= i,
            n == promoted_extra(header, i as nat),
        decreases header.len() - i,
    {
        if header[i] >= 128 { n += 1; }
        i += 1;
    }
    n
}

/// The reader has identified the actual byte order and normalized the label.
#[derive(Clone, Copy, Debug)]
pub enum Declaration { Detected, Utf16, Exact(Encoding), Ascii, Unsupported }

pub fn xml_declaration(version: &[u8], standalone: Option<&[u8]>,
    label: Declaration, detected: Encoding, ascii: bool) -> (ok: bool)
    ensures ok == (
        version.len() >= "1.0".spec_bytes().len()
        && (forall|j: int| 0 <= j < "1.0".spec_bytes().len() ==>
            #[trigger] version@[j] == "1.0".spec_bytes()[j])
        && match standalone {
            None => true,
            Some(v) => v@ == "yes".spec_bytes() || v@ == "no".spec_bytes(),
        }
        && match label {
            Declaration::Detected => true,
            Declaration::Utf16 => detected == Encoding::Utf16Le || detected == Encoding::Utf16Be,
            Declaration::Exact(e) => e == detected,
            Declaration::Ascii => detected == Encoding::Utf8 && ascii,
            Declaration::Unsupported => false,
        }
    ),
{
    if !matches_at(version, "1.0".as_bytes(), 0) { return false; }
    let valid_standalone = match standalone {
        None => true,
        Some(value) => equal(value, "yes".as_bytes()) || equal(value, "no".as_bytes()),
    };
    if !valid_standalone { return false; }
    match label {
        Declaration::Detected => true,
        Declaration::Utf16 => matches!(detected, Encoding::Utf16Le | Encoding::Utf16Be),
        Declaration::Exact(e) => match e {
            Encoding::Utf8 => matches!(detected, Encoding::Utf8),
            Encoding::Utf16Le => matches!(detected, Encoding::Utf16Le),
            Encoding::Utf16Be => matches!(detected, Encoding::Utf16Be),
            Encoding::Utf32Le => matches!(detected, Encoding::Utf32Le),
            Encoding::Utf32Be => matches!(detected, Encoding::Utf32Be),
        },
        Declaration::Ascii => ascii && matches!(detected, Encoding::Utf8),
        Declaration::Unsupported => false,
    }
}

/// XDocument predefines both element prefixes. Namespace declarations
/// follow a separate rule and cannot rebind xmlns.
pub enum ElementPrefix { Xml, Xmlns, Ordinary }

pub fn element_prefix(prefix: &[u8]) -> (p: ElementPrefix)
    ensures
        (p is Xml) == (prefix@ == "xml".spec_bytes()),
        (p is Xmlns) == (prefix@ == "xmlns".spec_bytes()),
        (p is Ordinary) == (prefix@ != "xml".spec_bytes() && prefix@ != "xmlns".spec_bytes()),
{
    proof {
        reveal_strlit("xml");
        reveal_strlit("xmlns");
        vstd::string::is_ascii_spec_bytes("xml");
        vstd::string::is_ascii_spec_bytes("xmlns");
        assert("xml".spec_bytes().len() != "xmlns".spec_bytes().len());
    }
    if equal(prefix, "xml".as_bytes()) {
        ElementPrefix::Xml
    } else if equal(prefix, "xmlns".as_bytes()) {
        ElementPrefix::Xmlns
    } else {
        ElementPrefix::Ordinary
    }
}

/// A qualified attribute with local name xmlns is an ordinary attribute
/// unless its prefix is xmlns. The caller also tests colliding local names
/// with their leading escape characters removed.
pub fn ordinary_xmlns(prefix: &[u8], local: &[u8]) -> (yes: bool)
    ensures yes == (prefix.len() > 0 && prefix@ != "xmlns".spec_bytes()
        && local@ == "xmlns".spec_bytes()),
{
    !prefix.is_empty() && !equal(prefix, "xmlns".as_bytes()) && equal(local, "xmlns".as_bytes())
}

/// Declarations are unique per start tag. The xmlns prefix is reserved.
pub fn namespace_declaration(prefix: Option<&[u8]>, duplicate: bool) -> (ok: bool)
    ensures ok == (!duplicate && match prefix {
        None => true,
        Some(p) => p@ != "xmlns".spec_bytes(),
    }),
{
    !duplicate && match prefix {
        None => true,
        Some(p) => !equal(p, "xmlns".as_bytes()),
    }
}

/// A named prefix cannot be bound to an empty URI. The default can be reset.
pub fn valid_namespace_binding(prefixed: bool, uri: &[u8]) -> (ok: bool)
    ensures ok == (!prefixed || uri@.len() > 0),
{
    !prefixed || !uri.is_empty()
}

/// The caller removes only XML whitespace from a decoded xml:space value.
pub fn valid_xml_space(value: &[u8]) -> (ok: bool)
    ensures ok == (value@ == "default".spec_bytes() || value@ == "preserve".spec_bytes()),
{
    equal(value, "default".as_bytes()) || equal(value, "preserve".as_bytes())
}

pub open spec fn member(unit: u16, ranges: &[(u16, u16)]) -> bool {
    exists|j: int| 0 <= j < ranges.len() && #[trigger] ranges@[j].0 <= unit <= ranges@[j].1
}

fn in_ranges(unit: u16, ranges: &[(u16, u16)]) -> (found: bool)
    ensures found == member(unit, ranges),
{
    let mut i = 0;
    while i < ranges.len()
        invariant
            i <= ranges.len(),
            forall|j: int| 0 <= j < i ==> !(#[trigger] ranges@[j].0 <= unit <= ranges@[j].1),
        decreases ranges.len() - i,
    {
        if ranges[i].0 <= unit && unit <= ranges[i].1 {
            assert(ranges@[i as int].0 <= unit <= ranges@[i as int].1);
            return true;
        }
        i += 1;
    }
    false
}

/// XML 1.0 fourth edition uses separate NCName start and continuation sets.
pub fn xml_name_unit(unit: u16, first: bool, starts: &[(u16, u16)], extra: &[(u16, u16)]) -> (ok: bool)
    ensures ok == (member(unit, starts) || (!first && member(unit, extra))),
{
    in_ranges(unit, starts) || (!first && in_ranges(unit, extra))
}

/// An unmarked stream initially promotes one byte per code unit. A name
/// continuation means a PI. Otherwise a declaration needs XML whitespace.
pub fn xml_initial_unit(byte: u8, starts: &[(u16,u16)], extra: &[(u16,u16)]) -> (ok: bool)
    ensures ok == (byte == 9 || byte == 10 || byte == 13 || byte == 32 || byte == 58
        || member(byte as u16, starts) || member(byte as u16, extra)),
{
    matches!(byte, 9 | 10 | 13 | 32 | 58) || xml_name_unit(byte as u16, false, starts, extra)
}

/// The text decoder has already consumed the file's optional BOM.
pub fn xml_start(text: &[u8]) -> (ok: bool)
    ensures ok == (text.len() < 3 || text@[0] != 0xef || text@[1] != 0xbb || text@[2] != 0xbf),
{
    text.len() < 3 || text[0] != 0xef || text[1] != 0xbb || text[2] != 0xbf
}

/// The namespace-aware reader requires an unqualified name. Only a
/// validated leading declaration can use the reserved XML target.
pub fn xml_instruction(target: &[u8], suffix: &[u8], offset: usize, declared: bool) -> (ok: bool)
    ensures ok == (
        target.len() > 0
        && (forall|i: int| 0 <= i < target.len() ==> #[trigger] target@[i] != 58)
        && suffix.len() > 0
        && (suffix@ == "?>".spec_bytes() || suffix@[0] == 9
            || suffix@[0] == 10 || suffix@[0] == 13 || suffix@[0] == 32)
        && (target.len() != 3
            || (target@[0] != 88 && target@[0] != 120)
            || (target@[1] != 77 && target@[1] != 109)
            || (target@[2] != 76 && target@[2] != 108)
            || (declared && offset == 0 && target@[0] == 120 && target@[1] == 109 && target@[2] == 108))
    ),
{
    if target.is_empty() || suffix.is_empty() { return false; }
    if !matches!(suffix[0], 9 | 10 | 13 | 32) && !equal(suffix, "?>".as_bytes()) {
        return false;
    }
    let mut i = 0;
    while i < target.len()
        invariant
            i <= target.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] target@[j] != 58,
        decreases target.len() - i,
    {
        if target[i] == 58 { return false; }
        i += 1;
    }
    if target.len() != 3 { return true; }
    let x = target[0];
    let m = target[1];
    let l = target[2];
    if (x != 88 && x != 120) || (m != 77 && m != 109) || (l != 76 && l != 108) {
        return true;
    }
    declared && offset == 0 && x == 120 && m == 109 && l == 108
}

/// The Compile XML assertion has different namespace and substring semantics
/// from the project registration assertion.
pub fn blueprint_pattern(pattern: &[u8], prefix: &[u8]) -> (hit: bool)
    ensures hit == at(pattern, prefix, 0),
{
    matches_at(pattern, prefix, 0)
}

/// An empty default binding and the absence of a namespace both denote XNamespace.None.
pub fn unqualified(namespace: Option<&[u8]>) -> (yes: bool)
    ensures yes == match namespace { None => true, Some(ns) => ns@.len() == 0 },
{
    match namespace { None => true, Some(ns) => ns.is_empty() }
}

/// OrdinalCasing uses simple Greek capitals where Rust expands to two scalars.
/// The pinned CLR does not fold the Unicode 17 Beria Erfe supplementary pairs.
/// The supplied fallback is the single-scalar Rust uppercase or the input.
pub fn ordinal_upper(c: u32, fallback: u32) -> (key: u32)
    ensures
        key == (if c == 0x131 || c == 0x17f || 0x16ebb <= c <= 0x16ed3 { c as int }
            else if 0x1f80 <= c <= 0x1f87 || 0x1f90 <= c <= 0x1f97 || 0x1fa0 <= c <= 0x1fa7 { c + 8 }
            else if c == 0x1fb3 || c == 0x1fc3 || c == 0x1ff3 { c + 9 }
            else { fallback as int }),
{
    if c == 0x131 || c == 0x17f || matches!(c, 0x16ebb..=0x16ed3) { c }
    else if matches!(c, 0x1f80..=0x1f87) || matches!(c, 0x1f90..=0x1f97)
        || matches!(c, 0x1fa0..=0x1fa7) { c + 8 }
    else if c == 0x1fb3 || c == 0x1fc3 || c == 0x1ff3 { c + 9 }
    else { fallback }
}

pub fn forbidden_compile(unqualified: bool, name: &[u8], include: Option<&[u8]>, needle: &[u8]) -> (hit: bool)
    ensures hit == (unqualified && name@ == "Compile".spec_bytes()
        && match include {
            Some(value) => exists|i: int| at(value, needle, i),
            None => false,
        }),
{
    if !unqualified || !equal(name, "Compile".as_bytes()) { return false; }
    match include { None => false, Some(v) => contains_bytes(v, needle) }
}

fn contains_bytes(value: &[u8], needle: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| at(value, needle, i)),
{
    let mut i = 0;
    loop
        invariant
            i <= value.len(),
            forall|j: int| 0 <= j < i ==> !at(value, needle, j),
        decreases value.len() - i,
    {
        if matches_at(value, needle, i) {
            assert(at(value, needle, i as int));
            return true;
        }
        if i == value.len() {
            assert forall|j: int| !at(value, needle, j) by { if j >= i { assert(j == i || j > value.len()); } }
            return false;
        }
        i += 1;
    }
}

/// Membership in a group is by path. Test identity is case-insensitive.
/// External records have already passed their per-product owner validation.
pub fn production_debt(group: usize, local: usize, external: usize) -> (flags: (bool, bool))
    ensures flags.0 == (group > 1), flags.1 == (local as int + external as int != 1),
{
    (group > 1, !((local == 1 && external == 0) || (local == 0 && external == 1)))
}

pub fn owner_debt(owner_matches: bool, references_owner: bool) -> (flags: (bool, bool))
    ensures flags.0 == !owner_matches,
        flags.1 == (owner_matches && !references_owner),
{
    (!owner_matches, owner_matches && !references_owner)
}

/// Check test-to-test edges for all test roles, including cross-cutting tests.
pub fn edge_debt(owned: bool, test: bool, production_target: bool,
    expected_target: bool, test_target: bool) -> (flags: (bool, bool))
    ensures flags.0 == (owned && production_target && !expected_target),
        flags.1 == (test && test_target),
{
    (owned && production_target && !expected_target, test && test_target)
}

/// Both endpoints of a debt are relevant to both members of the pair.
/// The caller supplies the normalized (OrdinalIgnoreCase) identity keys.
pub fn touches_pair(subject: &[u8], related: &[u8], test: &[u8], owner: &[u8]) -> (hit: bool)
    ensures hit == (subject@ == test@ || subject@ == owner@
        || related@ == test@ || related@ == owner@),
{
    equal(subject, test) || equal(subject, owner)
        || equal(related, test) || equal(related, owner)
}

/// An empty enumeration or an enumeration with only affected pairs fails.
pub fn has_clean_pair(affected: &[bool]) -> (found: bool)
    ensures found == (exists|i: int| 0 <= i < affected.len() && !#[trigger] affected@[i]),
{
    first_failure(affected).is_some()
}
}
