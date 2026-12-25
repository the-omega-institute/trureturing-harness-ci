#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    InvalidOperation,
    DecoderFallback,
    ArgumentOutOfRange,
}

// The CLI catches read errors and prints only the message. Direct batch
// assertions also observe the exception type, including reader-thread errors.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    Invalid(String),
    Decoder(String),
}

impl Clone for ReadError {
    fn clone(&self) -> (copy: Self)
        ensures copy == *self,
    {
        match self {
            Self::Invalid(message) => Self::Invalid(message.clone()),
            Self::Decoder(message) => Self::Decoder(message.clone()),
        }
    }
}

impl ReadError {
    pub fn message(&self) -> (text: &str)
        ensures
            self matches ReadError::Invalid(value) ==> text@ == value@,
            self matches ReadError::Decoder(value) ==> text@ == value@,
    {
        match self {
            Self::Invalid(message) | Self::Decoder(message) => message.as_str(),
        }
    }

    pub fn exception(&self) -> (pair: (FailureKind, &'static str))
        ensures
            (self is Invalid) ==> (pair.0 is InvalidOperation
                && pair.1@ == "System.InvalidOperationException"@),
            (self is Decoder) ==> (pair.0 is DecoderFallback
                && pair.1@ == "System.Text.DecoderFallbackException"@),
    {
        match self {
            Self::Invalid(_) => (FailureKind::InvalidOperation, "System.InvalidOperationException"),
            Self::Decoder(_) => (FailureKind::DecoderFallback, "System.Text.DecoderFallbackException"),
        }
    }
}

pub fn structural_exclusion(docs: bool, manifest: bool, backfill: bool, digestion: bool,
    frozen: bool, blueprint: bool, markdown: bool) -> (excluded: bool)
    ensures excluded == (docs || manifest || backfill || digestion || frozen || (blueprint && markdown)),
{
    docs || manifest || backfill || digestion || frozen || (blueprint && markdown)
}

pub fn capacity_exclusions(structural: bool, dossier: bool, library: bool,
    claude: bool, data: bool) -> (flags: u32)
    ensures flags <= 3,
        (flags == 1 || flags == 3) == (structural || dossier),
        (flags >= 2) == (structural || library || claude || data),
{
    let lines = structural || library || claude || data;
    if structural || dossier {
        if lines { 3 } else { 1 }
    } else if lines { 2 } else { 0 }
}

pub open spec fn lf_count(text: Seq<u16>, n: nat) -> nat
    decreases n
{
    if n == 0 { 0 }
    else { lf_count(text, (n - 1) as nat) + (if text[n - 1] == 10 { 1nat } else { 0nat }) }
}

pub fn artifact_lines(text: &[u16]) -> (count: usize)
    requires text.len() < usize::MAX,
    ensures count == lf_count(text@, text.len() as nat)
        + (if text.len() > 0 && text@[text.len() - 1] == 10 { 0int } else { 1int }),
        count <= text.len() + 1,
{
    let mut i = 0;
    let mut lines = 0usize;
    while i < text.len()
        invariant lines <= i <= text.len(), text.len() < usize::MAX,
            lines == lf_count(text@, i as nat),
        decreases text.len() - i,
    {
        if text[i] == 10 { lines += 1; }
        proof { reveal_with_fuel(lf_count, 2); }
        i += 1;
    }
    if i > 0 && text[i - 1] == 10 { lines } else { lines + 1 }
}

pub fn current_capacity(count: u32, soft: u32, hard: u32, directory: bool, tolerance: u32)
    -> (level: u8)
    ensures level <= 2,
        directory ==> ((level == 2) == (count > tolerance) && level != 1),
        !directory ==> ((level == 2) == (count > hard)
            && (level == 1) == (soft < count <= hard)),
{
    if directory {
        if count > tolerance { 2 } else { 0 }
    } else if count > hard { 2 }
    else if count > soft { 1 }
    else { 0 }
}

pub fn capacity_audit_blocks(count: u32, hard: u32, directory: bool, tolerance: u32)
    -> (blocks: bool)
    ensures blocks == (if directory { count > tolerance } else { count > hard }),
{
    current_capacity(count, hard, hard, directory, tolerance) == 2
}

pub fn audit_batch(used: usize, frame: usize, target: usize, maximum: usize)
    -> (split: Option<bool>)
    ensures
        split.is_none() == (frame > maximum),
        split.is_some() ==> split.unwrap() == (used != 0 && used as int + frame as int > target),
{
    if frame > maximum { None }
    else { Some(used != 0 && (used > target || frame > target - used)) }
}

pub fn git_batch_end(start: usize, size: usize, len: usize) -> (end: Option<usize>)
    ensures
        end.is_some() == ((start as int + size as int) < len),
        end.is_some() ==> end.unwrap() as int == start as int + size as int && end.unwrap() < len,
{
    if start >= len || size >= len - start { None } else { Some(start + size) }
}

pub fn git_batch_boundary(terminal: bool, complete: bool, next: i32) -> (ok: bool)
    ensures ok == (if terminal { next == -1 } else { complete && next == 10 }),
{
    if terminal { next == -1 } else { complete && next == 10 }
}

pub fn command_status(has_arguments: bool, failed: bool, violations: usize) -> (exit: i32)
    ensures
        (exit == 2) == (has_arguments || failed),
        (exit == 1) == (!has_arguments && !failed && violations > 0),
        (exit == 0) == (!has_arguments && !failed && violations == 0),
        0 <= exit <= 2,
{
    if has_arguments || failed { 2 }
    else if violations > 0 { 1 }
    else { 0 }
}

pub fn stage_zero(stage: bool, extra: bool, duplicate: bool) -> (ok: bool)
    ensures ok == (stage && !extra && !duplicate),
{
    stage && !extra && !duplicate
}

pub fn blob_fields(object: bool, blob: bool, size: bool, extra: bool) -> (ok: bool)
    ensures ok == (object && blob && size && !extra),
{
    object && blob && size && !extra
}

// NumberStyles.None, after stripping terminal NULs. A failed prefix
// remains invalid. Accumulate in the non-negative System.Int32 range.
pub open spec fn decimal(bytes: Seq<u8>, n: nat) -> int
    decreases n
{
    if n == 0 { 0 }
    else {
        let prefix = decimal(bytes, (n - 1) as nat);
        let c = bytes[n - 1];
        if prefix < 0 || !(48 <= c <= 57) { -1 }
        else { 10 * prefix + c - 48 }
    }
}

pub fn byte_count(bytes: &[u8]) -> (size: Option<usize>)
    ensures
        size.is_some() == (bytes.len() > 0 && 0 <= decimal(bytes@, bytes.len() as nat) <= i32::MAX),
        size.is_some() ==> size.unwrap() == decimal(bytes@, bytes.len() as nat),
{
    let mut i = 0;
    let mut value = 0u32;
    let mut valid = true;
    while i < bytes.len()
        invariant i <= bytes.len(), value <= i32::MAX,
            valid == (0 <= decimal(bytes@, i as nat) <= i32::MAX),
            valid ==> value == decimal(bytes@, i as nat),
        decreases bytes.len() - i,
    {
        let c = bytes[i];
        if !(48..=57).contains(&c) {
            valid = false;
        } else if valid {
            let digit = (c - 48) as u32;
            if value > 214748364 || (value == 214748364 && digit > 7) {
                valid = false;
            } else {
                value = 10 * value + digit;
            }
        }
        proof { reveal_with_fuel(decimal, 2); }
        i += 1;
    }
    if valid && i > 0 { Some(value as usize) } else { None }
}

pub fn inventory_size(entries: usize, fields: usize, terminal: bool) -> (ok: bool)
    ensures ok == (fields as int == entries as int + 1 && terminal),
{
    fields != 0 && fields - 1 == entries && terminal
}

pub fn batch_body(expected: usize, declared: usize, offset: usize, bytes: &[u8]) -> (end: Option<usize>)
    ensures
        end.is_some() == (declared == expected && offset as int + declared < bytes.len()
                           && bytes@[offset as int + declared] == 10),
        end.is_some() ==> end.unwrap() as int == offset as int + declared,
{
    if declared != expected { return None; }
    let i = git_batch_end(offset, declared, bytes.len())?;
    if git_batch_boundary(false, true, bytes[i] as i32) { Some(i) } else { None }
}

pub fn compare_streams(exit: bool, output: bool, error: bool) -> (first_failure: u8)
    ensures
        (first_failure == 0) == (exit && output && error),
        (first_failure == 1) == !exit,
        (first_failure == 2) == (exit && !output),
        (first_failure == 3) == (exit && output && !error),
{
    if !exit { 1 } else if !output { 2 } else if !error { 3 } else { 0 }
}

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
pub fn string_start(index: usize, length: usize) -> (start: usize)
    ensures start <= index, start <= length,
        start == if index <= 20 || length <= 41 { 0int }
        else if index - 20 < length - 41 { index - 20 } else { length - 41 },
{
    if index <= 20 || length <= 41 { 0 }
    else if index - 20 < length - 41 { index - 20 } else { length - 41 }
}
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

// The callback checks each captured body before ReadFiles can inspect
// the command status. Metadata callbacks have no 700-byte assertion.
pub fn interaction(body:bool,limit:usize,bytes:usize,expected:usize) -> (problem:u8)
    ensures
        (problem==1) == (body && limit!=expected),
        (problem==2) == (body && limit==expected && !(1<=bytes<=limit)),
        (problem==0) == (!body || (limit==expected && 1<=bytes<=limit)),
{
    if !body {0}
    else if limit!=expected {1}
    else if bytes==0 || bytes>limit {2}
    else {0}
}

pub fn batch_checks(batches:usize,bytes:usize,expected:usize,maximum:usize) -> (problem:u8)
    ensures
        (problem==1) == (batches!=expected),
        (problem==2) == (batches==expected && bytes<=maximum),
        (problem==0) == (batches==expected && bytes>maximum),
{
    if batches!=expected {1}
    else if bytes<=maximum {2}
    else {0}
}
}
