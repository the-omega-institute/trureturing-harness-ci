#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

/// The caller fixes the representation before a file is read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ReferenceForm { Image, Tables }

/// Never choose a different reader when the selected representation is
/// damaged. The digest covers the complete bytes given to that reader.
pub(crate) fn reference_allowed(form: ReferenceForm, prefix: &[u8], digest: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (digest@ == expected@ && digest.len() == 64 &&
        ((form is Tables) == (prefix@ == "BSJB".spec_bytes()))),
{
    let tables = match form {
        ReferenceForm::Image => false,
        ReferenceForm::Tables => true,
    };
    digest.len() == 64 && same_bytes(digest, expected) &&
        tables == same_bytes(prefix, "BSJB".as_bytes())
}

/// Only the executable inventory may request the entry metadata capability.
/// A producer registered against the wrong row must stop the entire plan.
pub(crate) fn entry_route(id: &[u8], entries: bool) -> (ok: bool)
    ensures ok == (entries == (id@ == "48be99a4-083d-6755-88ed-37b7be6a4b44".spec_bytes())),
{
    entries == same_bytes(id, "48be99a4-083d-6755-88ed-37b7be6a4b44".as_bytes())
}

/// The type census consumes occupied roots as well as public types.
/// Only a pinned call may route that case, even in a mixed selection.
pub(crate) fn census_route(id: &[u8], census: bool, pinned: bool) -> (ok: bool)
    ensures ok == ((id@ == "3eea5fe0-b031-9efc-09d3-4b5b23b71344".spec_bytes()) == census
        && (census ==> pinned)),
{
    let selected = same_bytes(id, "3eea5fe0-b031-9efc-09d3-4b5b23b71344".as_bytes());
    selected == census && (!census || pinned)
}

/// Creating the input as a directory prevents restoration. Creating
/// its missing parent changes the observed failure on the next run.
pub(crate) fn file_conflict(parent: bool, file: bool) -> (reject: bool)
    ensures reject == (parent || file),
{
    parent || file
}

/// An inventory must use the caller's trusted absolute Git command.
/// A direct read does not require Git.
pub(crate) fn can_query(inventory: bool, absolute_git: bool) -> (ok: bool)
    ensures ok == (!inventory || absolute_git),
{
    !inventory || absolute_git
}


/// The four revision arguments and the other literal fixtures may not
/// acquire a checkout read. Only the original file theory has that input.
pub(crate) fn valid_remote_input(id: &[u8], path: Option<&[u8]>) -> (ok: bool)
    ensures ok == (if id@ == "f67f0615-6c77-bf42-d136-e4892be0764c".spec_bytes() {
        path is Some && path->Some_0@ == "tools/tests/StrataLint.Tests/Commands/WorktreeCommandTests.cs".spec_bytes()
    } else {
        path is None
    }),
{
    let file = same_bytes(id, "f67f0615-6c77-bf42-d136-e4892be0764c".as_bytes());
    match path {
        Some(p) => file && same_bytes(p, "tools/tests/StrataLint.Tests/Commands/WorktreeCommandTests.cs".as_bytes()),
        None => !file,
    }
}

/// All checkout-dependent selections share the same protected roots.
/// Running the independent assembly budget alone needs none of them.
pub(crate) fn protect_roots(project: bool, copy: bool, cold: bool) -> (required: bool)
    ensures
        project ==> required,
        copy ==> required,
        cold ==> required,
        required ==> project || copy || cold,
{
    project || copy || cold
}

/// The longest installation suffix is /architecture-sources/ and
/// a 64-byte hash. Leave space for the kernel's final NUL byte.
pub(crate) fn fits_installation(bytes: usize, limit: usize) -> (fits: bool)
    ensures fits == (bytes as int + 86 < limit as int),
{
    limit > 86 && bytes < limit - 86
}

/// Identical missing suffixes collide only under the same directory.
pub(crate) fn same_parent(
    input_device: u64, input_inode: u64, report_device: u64, report_inode: u64,
) -> (same: bool)
    ensures
        same ==> input_device == report_device && input_inode == report_inode,
        !same ==> input_device != report_device || input_inode != report_inode,
{
    input_device == report_device && input_inode == report_inode
}

/// Only direct table members in the installed groups are reserved.
pub(crate) fn member_conflict(same_group: bool, direct: bool, table: bool) -> (reject: bool)
    ensures reject == (same_group && direct && table),
{
    same_group && direct && table
}

pub(crate) enum DirectoryStep {
    Protect,
    Dangling,
    Traverse,
}

/// Only the output spelling can request creation. Expanding a link may
/// visit a directory supplied by a previous component of that spelling.
pub(crate) fn directory_step(
    collision: bool, may_create: bool, supplied: bool,
) -> (step: DirectoryStep)
    ensures
        (step is Protect) == collision,
        (step is Dangling) == (!collision && !may_create && !supplied),
        (step is Traverse) == (!collision && (may_create || supplied)),
{
    if collision {
        DirectoryStep::Protect
    } else if may_create || supplied {
        DirectoryStep::Traverse
    } else {
        DirectoryStep::Dangling
    }
}

/// Export must preserve the roots for the next selection as well.
pub(crate) fn export_allowed(
    working: bool, lexical: bool, canonical: bool, scratch: bool,
) -> (ok: bool)
    ensures
        ok ==> !working && !lexical && !canonical && !scratch,
        !ok ==> working || lexical || canonical || scratch,
{
    !working && !lexical && !canonical && !scratch
}

/// Compare the complete observed byte slices without path normalization.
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

spec fn valid_field(field: &[u8]) -> bool {
    field.len() > 0 &&
        forall|i: int| 0 <= i < field.len() ==>
            #[trigger] field@[i] != 0 && field@[i] != 9 && field@[i] != 10 && field@[i] != 13
}

/// Fields are nonempty. The wire form has one tab between fields
/// and one LF after every row. Reject ambiguous input before appending.
fn manifest_field(out: &mut Vec<u8>, field: &[u8], last: bool) -> (ok: bool)
    ensures
        ok == valid_field(field),
        !ok ==> out@ == old(out)@,
        ok ==> out@ == (old(out)@ + field@).push(if last { 10u8 } else { 9u8 }),
{
    if field.is_empty() { return false; }
    let mut i = 0;
    while i < field.len()
        invariant
            i <= field.len(),
            forall|j:int| 0 <= j < i ==>
                #[trigger] field@[j] != 0 && field@[j] != 9 && field@[j] != 10 && field@[j] != 13,
        decreases field.len() - i,
    {
        if field[i] == 0 || field[i] == 9 || field[i] == 10 || field[i] == 13 {
            return false;
        }
        i += 1;
    }
    out.extend_from_slice(field);
    out.push(if last { 10 } else { 9 });
    true
}

/// Byte fields from an ordered reference selection, before any file access.
#[derive(Clone, Copy)]
pub(crate) struct ManifestRow<'a> {
    pub name: &'a [u8],
    pub identity: &'a [u8],
    pub mvid: &'a [u8],
    pub digest: &'a [u8],
}

spec fn valid_row(scope: &[u8], row: ManifestRow) -> bool {
    valid_field(scope) && valid_field(row.name) && valid_field(row.identity)
        && valid_field(row.mvid) && valid_field(row.digest)
}

spec fn manifest_prefix(scope: Seq<u8>, rows: Seq<ManifestRow>, n: nat) -> Seq<u8>
    recommends n <= rows.len()
    decreases n,
{
    if n == 0 {
        Seq::empty()
    } else {
        let row = rows[n - 1];
        let bytes = manifest_prefix(scope, rows, (n - 1) as nat);
        (((((bytes + scope).push(9u8) + row.name@).push(9u8) + row.identity@).push(9u8)
            + row.mvid@).push(9u8) + row.digest@).push(10u8)
    }
}

/// Encode all valid rows in order. A malformed field rejects the entire group.
pub(crate) fn manifest_bytes(scope: &[u8], rows: &[ManifestRow]) -> (bytes: Option<Vec<u8>>)
    ensures
        (bytes is Some) == (forall|j: int| 0 <= j < rows.len() ==>
            valid_row(scope, #[trigger] rows@[j])),
        bytes matches Some(wire) ==> wire@ == manifest_prefix(scope@, rows@, rows@.len()),
{
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len()
        invariant
            i <= rows.len(),
            out@ == manifest_prefix(scope@, rows@, i as nat),
            forall|j: int| 0 <= j < i ==> valid_row(scope, #[trigger] rows@[j]),
        decreases rows.len() - i,
    {
        let row = &rows[i];
        if !manifest_field(&mut out, scope, false)
            || !manifest_field(&mut out, row.name, false)
            || !manifest_field(&mut out, row.identity, false)
            || !manifest_field(&mut out, row.mvid, false)
            || !manifest_field(&mut out, row.digest, true)
        {
            assert(!valid_row(scope, rows@[i as int]));
            return None;
        }
        i += 1;
    }
    Some(out)
}

/// Bind the entire ordered input of one group to its independently
/// supplied digest. No missing or repeated file is admissible here.
pub(crate) fn manifest_matches(
    count: usize, distinct: usize, observed: &[u8], expected: &[u8],
) -> (ok: bool)
    ensures ok == (count > 0 && count == distinct && expected.len() == 32 &&
        observed@ == expected@),
{
    count != 0 && count == distinct && expected.len() == 32 && same_bytes(observed, expected)
}

pub(crate) enum ReferenceStep { Read, Reuse, Conflict }

/// Only identical declarations of a path in one scope share a read.
pub(crate) fn reference_step(
    repeat: Option<bool>, new_owner: bool, new_module: bool,
) -> (step: ReferenceStep)
    ensures
        (step is Read) == (repeat.is_none() && new_owner && new_module),
        (step is Reuse) == (repeat == Some(true)),
        (step is Conflict) == (repeat == Some(false)
            || (repeat.is_none() && (!new_owner || !new_module))),
{
    match repeat {
        Some(true) => ReferenceStep::Reuse,
        None if new_owner && new_module => ReferenceStep::Read,
        _ => ReferenceStep::Conflict,
    }
}

/// Both the assembly display identity and the module version ID must match.
pub(crate) fn reference_identity(
    identity: &[u8], expected_identity: &[u8], mvid: &[u8], expected_mvid: &[u8],
) -> (ok: bool)
    ensures ok == (identity@ == expected_identity@ && mvid@ == expected_mvid@),
{
    same_bytes(identity, expected_identity) && same_bytes(mvid, expected_mvid)
}

/// ECMA-335 II.23.1.15. Check visibility against the NestedClass table.
/// None means the definition cannot be classified consistently.
pub(crate) fn public_definition(flags: u32, nested: bool, name: &[u8]) -> (decision: Option<bool>)
    ensures
        decision == Some(true) <==> name.len() > 0 && !nested && (flags & 7u32) == 1,
        decision == Some(false) <==> name.len() > 0 && (
            (!nested && (flags & 7u32) == 0) || (nested && (flags & 7u32) >= 2)),
        decision.is_none() <==> name.len() == 0 || nested != ((flags & 7u32) >= 2),
{
    let visibility = flags & 7;
    if name.is_empty() || nested != (visibility >= 2) {
        None
    } else {
        Some(visibility == 1)
    }
}

/// ECMA-335 II.23.1.15. The Interface flag qualifies the same public
/// top-level definition. It cannot expose an internal or nested type.
pub(crate) fn definition_kind(
    flags: u32, nested: bool, name: &[u8],
) -> (decision: Option<(bool, bool)>)
    ensures
        decision.is_none() <==> name.len() == 0 || nested != ((flags & 7u32) >= 2),
        decision matches Some((public, interface)) ==> (
            public == (!nested && (flags & 7u32) == 1) &&
            interface == (public && (flags & 0x20u32) != 0)),
{
    let public = public_definition(flags, nested, name)?;
    Some((public, public && (flags & 0x20) != 0))
}

/// A direct interface implementation must preserve the entire constructed
/// signature, including the distinction between !0, !!0 and a closed argument.
pub(crate) fn direct_conversion(
    byref_like: bool, actual: &[u8], required: &[u8],
) -> (ok: bool)
    ensures ok == (!byref_like && required.len() > 0 && actual@ == required@),
{
    !byref_like && !required.is_empty() && same_bytes(actual, required)
}

/// ECMA-335 II.23.1.10. The binding surface accepts public static methods
/// with the extension marker, and ordinary public instance methods.
pub(crate) fn callable_member(
    flags: u16, extension: bool, marked: bool, ordinary: bool,
) -> (ok: bool)
    ensures ok == ((flags & 7u16) == 6 && ((flags & 0x10u16) != 0) == extension
        && marked == extension && (flags & 0x1c00u16) == 0 && ordinary),
{
    flags & 7 == 6 && (flags & 0x10 != 0) == extension && extension == marked
        && flags & 0x1c00 == 0 && ordinary
}

/// The caller rejects every unsupported or duplicate overload. The first
/// signature is mandatory only when claiming a particular extension method.
pub(crate) fn overload_set(extension: bool, count: usize, first: bool) -> (ok: bool)
    ensures ok == (count > 0 && (extension ==> first)),
{
    count != 0 && (!extension || first)
}

/// A public method with the same name competes with the required value.
/// Reject reserved access flags as well. Static and instance methods both count.
pub(crate) fn ordinal_method_conflict(flags: u16, name: &[u8]) -> (conflict: bool)
    ensures conflict == ((flags & 7u16) >= 6 && name@ == "Ordinal".spec_bytes()),
{
    flags & 7 >= 6 && same_bytes(name, "Ordinal".as_bytes())
}

/// A partial selection cannot substantiate a positive extension query.
pub(crate) fn complete_extensions(
    runtime: bool, collections: bool, facts: &[bool],
) -> (ok: bool)
    ensures ok == (runtime && collections && facts.len() == 9
        && (forall|i: int| 0 <= i < facts.len() ==> facts@[i])),
{
    if !runtime || !collections || facts.len() != 9 {
        return false;
    }
    let mut i: usize = 0;
    while i < facts.len()
        invariant
            i <= facts.len(),
            forall|k: int| 0 <= k < i ==> facts@[k],
        decreases facts.len() - i,
    {
        if !facts[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Every declaration must be accounted for by an inspected image or an
/// identical repeat. An empty observation cannot authorize exclusion.
pub(crate) fn complete_roots(
    declared: usize, inspected: usize, repeated: usize, roots: usize,
) -> (complete: bool)
    ensures complete == (inspected > 0 && roots > 0 && inspected + repeated == declared),
{
    inspected > 0 && roots > 0 && inspected <= declared && repeated == declared - inspected
}

pub(crate) enum MetadataRoot { Skip, Namespace, GlobalType }

/// Visibility is deliberately irrelevant to the occupied root.
pub(crate) fn metadata_root(module: bool, nested: bool, namespaced: bool) -> (root: MetadataRoot)
    ensures
        (root is Skip) == (module || nested),
        (root is Namespace) == (!module && !nested && namespaced),
        (root is GlobalType) == (!module && !nested && !namespaced),
{
    if module || nested {
        MetadataRoot::Skip
    } else if namespaced {
        MetadataRoot::Namespace
    } else {
        MetadataRoot::GlobalType
    }
}

/// Select the first namespace segment or the global type before its CLR arity.
pub(crate) fn root_end(text: &[u8], namespace: bool) -> (end: usize)
    ensures
        end <= text.len(),
        end < text.len() ==> text@[end as int] == (if namespace { 46u8 } else { 96u8 }),
        forall|i:int| 0 <= i < end ==> #[trigger] text@[i] != (if namespace { 46u8 } else { 96u8 }),
{
    let separator = if namespace { 46u8 } else { 96u8 };
    let mut end = 0;
    while end < text.len() && text[end] != separator
        invariant
            end <= text.len(),
            forall|i:int| 0 <= i < end ==> #[trigger] text@[i] != separator,
        decreases text.len() - end,
    {
        end += 1;
    }
    end
}

/// A forwarder contributes its own root. A nested export must point to
/// another export. The reader checks the resulting chains for cycles.
pub(crate) fn export_parent(
    assembly: bool, flags: u32, hint: u32, target: u32, bound: u32,
) -> (parent: Option<u32>)
    ensures
        (parent == Some(0u32)) <==> assembly && flags == 0x00200000
            && hint == 0 && 0 < target <= bound,
        (parent.is_some() && parent != Some(0u32)) <==> !assembly && flags == 0
            && hint == 0 && 0 < target <= bound,
        parent.is_some() && !assembly ==> parent == Some(target),
{
    if target == 0 || target > bound || hint != 0 {
        None
    } else if assembly && flags == 0x00200000 {
        Some(0)
    } else if !assembly && flags == 0 {
        Some(target)
    } else {
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ArchitectureInput {
    Candidate,
    CheckoutFile,
    Issued,
}

pub fn architecture_input(candidate: bool, checkout_file: bool) -> (input: ArchitectureInput)
    ensures
        (input is Candidate) == candidate,
        (input is CheckoutFile) == (!candidate && checkout_file),
        (input is Issued) == (!candidate && !checkout_file),
{
    if candidate {
        ArchitectureInput::Candidate
    } else if checkout_file {
        ArchitectureInput::CheckoutFile
    } else {
        ArchitectureInput::Issued
    }
}

/// The Git index and deletions both outrank re-created untracked files.
pub fn registered_input(cached: bool, deleted: bool, installed: bool, untracked: bool)
    -> (input: ArchitectureInput)
    ensures
        (input is Candidate) == (cached || deleted),
        (input is CheckoutFile) == (!cached && !deleted && (installed || untracked)),
        (input is Issued) == (!cached && !deleted && !installed && !untracked),
{
    architecture_input(cached || deleted, installed || untracked)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Catalog {
    Selected,
    Historical,
    Absent,
}

pub(crate) fn catalog(selected: bool, historical: bool) -> (result: Catalog)
    ensures
        (result is Selected) == selected,
        (result is Historical) == (!selected && historical),
        (result is Absent) == (!selected && !historical),
{
    if selected { Catalog::Selected }
    else if historical { Catalog::Historical }
    else { Catalog::Absent }
}

pub type RegisteredName = &'static str;

pub const ARCHITECTURE_PROJECT: RegisteredName =
    "tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj";
pub const ARCHITECTURE_DLL: RegisteredName = "StrataLint.ArchitectureTests.dll";

pub fn project_test_assembly(project: &[u8], count: usize, option: &[u8], has_filter: bool)
    -> (assembly: Option<RegisteredName>)
    ensures assembly == if project@ == ARCHITECTURE_PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && option@ == "--filter".spec_bytes() && has_filter)) {
        Some(ARCHITECTURE_DLL)
    } else { None },
{
    if same_bytes(project, ARCHITECTURE_PROJECT.as_bytes())
        && (count == 1 || (count == 3 && same_bytes(option, "--filter".as_bytes()) && has_filter))
    {
        Some(ARCHITECTURE_DLL)
    } else {
        None
    }
}

pub fn prepared_project_path(name: &[u8]) -> (project: Option<RegisteredName>)
    ensures project == if name@ == ARCHITECTURE_DLL.spec_bytes() {
        Some(ARCHITECTURE_PROJECT)
    } else { None },
{
    if same_bytes(name, ARCHITECTURE_DLL.as_bytes()) {
        Some(ARCHITECTURE_PROJECT)
    } else {
        None
    }
}

/// Compare digests of the three original #459 files. The command only
/// reads their bytes. Source judgments always run against the live checkout.
pub(crate) fn prepared_identity(dll: &[u8], deps: &[u8], config: &[u8]) -> (ok: bool)
    ensures ok == (
        dll@ == "79d8f626df66b67e976aee4576e79185b5f228310d027457e1db5f77088c836f".spec_bytes()
        && deps@ == "2645e951535a151cdca17ee713ed5f823bdb38aa736481e5ac055b7c474d519c".spec_bytes()
        && config@ == "0443d3d0ff16be6ca053c0b2601beab25dd91c2c12e6865d289d6a272207081a".spec_bytes()),
{
    same_bytes(dll, "79d8f626df66b67e976aee4576e79185b5f228310d027457e1db5f77088c836f".as_bytes())
        && same_bytes(deps, "2645e951535a151cdca17ee713ed5f823bdb38aa736481e5ac055b7c474d519c".as_bytes())
        && same_bytes(config, "0443d3d0ff16be6ca053c0b2601beab25dd91c2c12e6865d289d6a272207081a".as_bytes())
}

/// Only the CLI installs handlers. A nonzero pending signal always stops
/// the plan after reaping Git, including if the operation succeeded.
pub(crate) fn resume_after_git(pending: usize) -> (decision: Result<(), i32>)
    ensures
        decision.is_ok() == (pending == 0),
        pending > 0 && pending <= 127 ==> decision == Err::<(), i32>(pending as i32),
        pending > 127 ==> decision == Err::<(), i32>(0i32),
{
    if pending == 0 { Ok(()) }
    else if pending <= 127 { Err(pending as i32) }
    else { Err(0) }
}

/// Only publish success after complete execution and any requested export.
pub(crate) fn command_status(
    selected: usize, executed: usize, methods: usize, status: i32, requested: bool, published: bool,
) -> (code: i32)
    ensures
        (code == 0) == (status == 0 && selected == executed && methods > 0 &&
            methods <= executed && requested == published),
        (code == 1) == (status == 1 && requested == published && methods > 0 &&
            methods <= executed <= selected),
        code == 0 || code == 1 || code == 2,
{
    if requested != published || methods == 0 || methods > executed || executed > selected {
        2
    } else if status == 0 && selected == executed {
        0
    } else if status == 1 {
        1
    } else {
        2
    }
}

/// A single xUnit case. Theory rows can share the same method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity<'a> {
    pub assembly: &'a str,
    pub class_name: &'a str,
    pub method_name: &'a str,
    pub display_name: &'a str,
    pub test_id: &'a str,
}

/// The installed profile has one fixed source of reference names. The
/// consumer IDs come from the same producers used to resolve the plan.
spec fn consumes(id: &str, consumers: &[&str]) -> bool {
    exists|j: int| 0 <= j < consumers.len() &&
        (#[trigger] consumers@[j]).spec_bytes() == id.spec_bytes()
}

fn consumes_references(id: &str, consumers: &[&str]) -> (needed: bool)
    ensures needed == consumes(id, consumers),
{
    let mut i = 0;
    while i < consumers.len()
        invariant i <= consumers.len(),
            forall|j: int| 0 <= j < i ==>
                (#[trigger] consumers@[j]).spec_bytes() != id.spec_bytes(),
        decreases consumers.len() - i,
    {
        if same_bytes(id.as_bytes(), consumers[i].as_bytes()) { return true; }
        i += 1;
    }
    false
}

pub(crate) fn needs_manifests(plan: &[Identity], consumers: &[&str]) -> (needed: bool)
    ensures needed == (exists|i: int| 0 <= i < plan.len() &&
        consumes((#[trigger] plan@[i]).test_id, consumers)),
{
    let mut i = 0;
    while i < plan.len()
        invariant i <= plan.len(),
            forall|j: int| 0 <= j < i ==> !consumes((#[trigger] plan@[j]).test_id, consumers),
        decreases plan.len() - i,
    {
        if consumes_references(plan[i].test_id, consumers) { return true; }
        i += 1;
    }
    false
}

type BudgetDigest = &'static str;
const LINUX_X64: BudgetDigest = "8f8d137fdbf3540ed3409521977fba5d5f436bcd9c0cf01d5822646217b2f98c";
const LINUX_ARM64: BudgetDigest = "218ceb65a87d813fcfb93d4ce958c7fdd427a8f34aaeee6b1fd33f142053e2d6";
const MACOS_ARM64: BudgetDigest = "4ac22288a2e5513c1b99e29b7025999a983f653f3d3fc826fee6dea64126a246";

/// Match the issued budget to the installed target.
pub(crate) fn installed_budget(os: &str, arch: &str, digest: &str) -> (ok: bool)
    ensures ok == (
        (os.spec_bytes() == "linux".spec_bytes() && arch.spec_bytes() == "x86_64".spec_bytes()
            && digest.spec_bytes() == LINUX_X64.spec_bytes())
        || (os.spec_bytes() == "linux".spec_bytes() && arch.spec_bytes() == "aarch64".spec_bytes()
            && digest.spec_bytes() == LINUX_ARM64.spec_bytes())
        || (os.spec_bytes() == "macos".spec_bytes() && arch.spec_bytes() == "aarch64".spec_bytes()
            && digest.spec_bytes() == MACOS_ARM64.spec_bytes())
    ),
{
    let arm = same_bytes(arch.as_bytes(), "aarch64".as_bytes());
    let linux = same_bytes(os.as_bytes(), "linux".as_bytes());
    (linux && same_bytes(arch.as_bytes(), "x86_64".as_bytes())
        && same_bytes(digest.as_bytes(), LINUX_X64.as_bytes()))
    || (linux && arm && same_bytes(digest.as_bytes(), LINUX_ARM64.as_bytes()))
    || (same_bytes(os.as_bytes(), "macos".as_bytes()) && arm
        && same_bytes(digest.as_bytes(), MACOS_ARM64.as_bytes()))
}

pub open spec fn same_method(a: Identity, b: Identity) -> bool {
    a.assembly.spec_bytes() == b.assembly.spec_bytes() &&
    a.class_name.spec_bytes() == b.class_name.spec_bytes() &&
    a.method_name.spec_bytes() == b.method_name.spec_bytes()
}

fn matches_method(a: &Identity, b: &Identity) -> (yes: bool)
    ensures yes == same_method(*a, *b)
{
    same_bytes(a.assembly.as_bytes(), b.assembly.as_bytes()) &&
    same_bytes(a.class_name.as_bytes(), b.class_name.as_bytes()) &&
    same_bytes(a.method_name.as_bytes(), b.method_name.as_bytes())
}

pub(crate) fn matches_next(plan: &[Identity], offset: usize, b: &Identity) -> (yes: bool)
    ensures yes == (offset < plan.len()
        && same_method(plan@[offset as int], *b)
        && plan@[offset as int].display_name.spec_bytes() == b.display_name.spec_bytes()
        && plan@[offset as int].test_id.spec_bytes() == b.test_id.spec_bytes())
{
    if offset >= plan.len() { return false; }
    let a = &plan[offset];
    matches_method(a, b) &&
    same_bytes(a.display_name.as_bytes(), b.display_name.as_bytes()) &&
    same_bytes(a.test_id.as_bytes(), b.test_id.as_bytes())
}

pub open spec fn first(rows: Seq<Identity>, i: int) -> bool {
    forall|j:int| 0 <= j < i ==> !same_method(#[trigger] rows[j], rows[i])
}

fn first_row(rows: &[Identity], i: usize) -> (yes: bool)
    requires i < rows.len(),
    ensures yes == first(rows@, i as int)
{
    let mut j = 0usize;
    while j < i
        invariant j <= i < rows.len(),
            forall|k:int| 0 <= k < j ==> !same_method(#[trigger] rows@[k], rows@[i as int]),
        decreases i - j,
    {
        if matches_method(&rows[j], &rows[i]) { return false; }
        j += 1;
    }
    true
}

pub open spec fn distinct(rows: Seq<Identity>, n: nat) -> nat
    decreases n,
{
    if n == 0 { 0 } else {
        distinct(rows, (n-1) as nat) + if first(rows, n-1) { 1nat } else { 0nat }
    }
}

pub(crate) fn methods(rows: &[Identity]) -> (count: usize)
    ensures count == distinct(rows@, rows.len() as nat),
        count <= rows.len(), rows.len() > 0 ==> count > 0,
{
    let mut i = 0usize;
    let mut n = 0usize;
    while i < rows.len()
        invariant n <= i <= rows.len(), i > 0 ==> n > 0,
            n == distinct(rows@, i as nat),
        decreases rows.len() - i,
    {
        if first_row(rows, i) { n += 1; }
        i += 1;
    }
    n
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome { Passed, Failed, Skipped, Error }

/// These are the events of an ordinary xUnit fact or theory. A guard
/// exception is unhandled here. An actual adapter skip is a different event.
#[derive(Debug, PartialEq, Eq)]
pub enum CaseResult {
    Passed,
    Assertion(String),
    AssertTrueWithMessage(String),
    LaunchFailed(String),
    InventoryTimeout(String),
    Argument(String),
    DirectoryNotFound(String),
    FileNotFound(String),
    UnauthorizedAccess(String),
    Io(String),
    InvalidData(String),
    Json(String),
    KeyNotFound(String),
    DecoderFallback(String),
    InvalidOperation(String),
    ArgumentOutOfRange(String),
    UnsupportedSyntax(String),
    HangGuard(String),
    Error(String),
}

pub(crate) enum CensusFailure { Finding, Source, Incomplete }

/// Preserve the diagnostic. A source or assertion failure counts as an
/// execution. Incomplete resolution never supplies a verdict on source types.
pub(crate) fn census_failure(kind: CensusFailure, message: String) -> (result: CaseResult)
    ensures
        kind is Finding ==> result == CaseResult::Assertion(message),
        kind is Source ==> result == CaseResult::InvalidOperation(message),
        kind is Incomplete ==> result == CaseResult::Error(message),
{
    match kind {
        CensusFailure::Finding => CaseResult::Assertion(message),
        CensusFailure::Source => CaseResult::InvalidOperation(message),
        CensusFailure::Incomplete => CaseResult::Error(message),
    }
}

impl CaseResult {
    pub fn verdict(&self) -> (state: Outcome)
        ensures
            (state is Passed) == (self is Passed),
            (state is Error) == (self is Error),
            (state is Failed) == !(self is Passed || self is Error),
            self is HangGuard ==> state is Failed,
            self is LaunchFailed || self is InventoryTimeout || self is AssertTrueWithMessage
                ==> state is Failed,
            !(state is Skipped),
    {
        match self {
            CaseResult::Passed => Outcome::Passed,
            CaseResult::Error(_) => Outcome::Error,
            CaseResult::Assertion(_) | CaseResult::InvalidOperation(_) |
            CaseResult::AssertTrueWithMessage(_) | CaseResult::LaunchFailed(_) |
            CaseResult::InventoryTimeout(_) |
            CaseResult::Argument(_) | CaseResult::DirectoryNotFound(_) |
            CaseResult::FileNotFound(_) | CaseResult::UnauthorizedAccess(_) |
            CaseResult::Io(_) | CaseResult::InvalidData(_) | CaseResult::Json(_) |
            CaseResult::KeyNotFound(_) | CaseResult::DecoderFallback(_) |
            CaseResult::ArgumentOutOfRange(_) | CaseResult::UnsupportedSyntax(_) |
            CaseResult::HangGuard(_) => Outcome::Failed,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub passed: usize,
    pub failed: usize,
    pub errors: usize,
}

/// A report contains errors as rows. The execution summary excludes
/// them from its executed case and distinct method counts.
pub(crate) fn matches_export(expected: &Counts, actual: &Counts, selected: usize, total: usize)
    -> (ok: bool)
    ensures ok == (0 < selected && selected == total &&
        actual.passed == expected.passed && actual.failed == expected.failed &&
        actual.errors == expected.errors &&
        expected.passed as int + expected.failed as int + expected.errors as int == selected),
{
    selected != 0 && selected == total &&
    expected.passed == actual.passed && expected.failed == actual.failed &&
    expected.errors == actual.errors &&
    expected.passed <= selected && expected.failed <= selected - expected.passed &&
    expected.errors == selected - expected.passed - expected.failed
}

pub(crate) fn executed(state: Outcome) -> (done: bool)
    ensures done == (state is Passed || state is Failed)
{
    matches!(state, Outcome::Passed | Outcome::Failed)
}

pub open spec fn occurs(rows: Seq<Outcome>, n: int, value: Outcome) -> bool {
    exists|j:int| 0 <= j < n && #[trigger] rows[j] == value
}

/// A failed test process returns before the unresolved hang check. Incomplete
/// runs and infrastructure failures cannot be classified as assertion results.
pub(crate) fn execution_exit(expected: usize, rows: &[Outcome]) -> (exit: Option<i32>)
    ensures
        exit.is_none() == (expected == 0 || rows.len() != expected),
        expected > 0 && rows.len() == expected ==> exit == Some(
            if occurs(rows@, rows.len() as int, Outcome::Error) { 2i32 }
            else if occurs(rows@, rows.len() as int, Outcome::Failed) { 1i32 }
            else if occurs(rows@, rows.len() as int, Outcome::Skipped) { 2i32 }
            else { 0i32 }),
        (exit == Some(0i32)) == (expected != 0 && rows.len() == expected &&
            forall|j:int| 0 <= j < rows.len() ==> #[trigger] rows@[j] == Outcome::Passed),
{
    if expected == 0 || expected != rows.len() { return None; }
    let mut i = 0usize;
    let mut skipped = false;
    let mut failed = false;
    while i < rows.len()
        invariant i <= rows.len(), expected > 0, expected == rows.len(),
            failed == occurs(rows@, i as int, Outcome::Failed),
            skipped == occurs(rows@, i as int, Outcome::Skipped),
            !occurs(rows@, i as int, Outcome::Error),
        decreases rows.len() - i,
    {
        match rows[i] {
            Outcome::Passed => (),
            Outcome::Failed => failed = true,
            Outcome::Skipped => skipped = true,
            Outcome::Error => return Some(2),
        }
        i += 1;
    }
    Some(if failed { 1 } else if skipped { 2 } else { 0 })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Comparison {
    Equal,
    NotEqual,
    Contains,
    NotContains,
}

pub open spec fn match_at(text: Seq<u8>, needle: Seq<u8>, i: int) -> bool {
    0 <= i && i + needle.len() <= text.len() && text.subrange(i, i + needle.len()) == needle
}

/// Check a substring of the case-folded field. Empty needles match at zero.
pub(crate) fn contains_bytes(text: &[u8], needle: &[u8]) -> (found: bool)
    ensures found == (exists|i:int| match_at(text@, needle@, i)),
{
    if needle.is_empty() {
        assert(text@.subrange(0, 0) =~= needle@);
        assert(match_at(text@, needle@, 0));
        return true;
    }
    let mut i = 0usize;
    while i < text.len()
        invariant
            needle.len() > 0,
            i <= text.len(),
            forall|k: int| k < i ==> !match_at(text@, needle@, k),
        decreases text.len() - i,
    {
        if needle.len() > text.len() - i {
            assert forall|j:int| !match_at(text@, needle@, j) by {};
            return false;
        }
        if same_bytes(&text[i..i + needle.len()], needle) {
            assert(match_at(text@, needle@, i as int));
            return true;
        }
        assert(!match_at(text@, needle@, i as int));
        i += 1;
    }
    assert forall|j:int| !match_at(text@, needle@, j) by {};
    false
}

/// An absent property has no positive match, including on a trait-free case.
pub(crate) fn accepts(op: Comparison, field: Option<&[u8]>, needle: &[u8]) -> (yes: bool)
    ensures
        yes == match field {
            None => op == Comparison::NotEqual || op == Comparison::NotContains,
            Some(s) => match op {
                Comparison::Equal => s@ == needle@,
                Comparison::NotEqual => s@ != needle@,
                Comparison::Contains => exists|i:int| match_at(s@, needle@, i),
                Comparison::NotContains => forall|i:int| !match_at(s@, needle@, i),
            },
        },
{
    match field {
        None => matches!(op, Comparison::NotEqual | Comparison::NotContains),
        Some(s) => match op {
            Comparison::Equal => same_bytes(s, needle),
            Comparison::NotEqual => !same_bytes(s, needle),
            Comparison::Contains => contains_bytes(s, needle),
            Comparison::NotContains => !contains_bytes(s, needle),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    And,
    Or,
}

/// Track the only fast-filter constructor failure reachable after a
/// successful reduction. Before its first condition the VSTest builder
/// checks the first join against a default equality operation. A leading
/// OR survives that check even if all later conditions use inequality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FastFilter {
    Start,
    LeadingOr,
    Other,
}

impl FastFilter {
    pub(crate) fn join(self, op: Join) -> (next: Self)
        ensures
            next != Self::Start,
            (next == Self::LeadingOr) == (op == Join::Or && self != Self::Other),
    {
        match (self, op) {
            (Self::Start | Self::LeadingOr, Join::Or) => Self::LeadingOr,
            _ => Self::Other,
        }
    }

    pub(crate) fn condition(self, op: Comparison) -> (next: Self)
        ensures
            next != Self::Start,
            (next == Self::LeadingOr) == (self == Self::LeadingOr && op == Comparison::NotEqual),
    {
        match (self, op) {
            (Self::LeadingOr, Comparison::NotEqual) => Self::LeadingOr,
            _ => Self::Other,
        }
    }
}

/// An open group is a barrier. Equal precedence is left associative.
pub(crate) fn reduce_before(top: Option<Join>, incoming: Join) -> (reduce: bool)
    ensures reduce == (top == Some(Join::And) ||
        (top == Some(Join::Or) && incoming == Join::Or)),
{
    match top {
        Some(Join::And) => true,
        Some(Join::Or) => matches!(incoming, Join::Or),
        None => false,
    }
}

/// Keep the positions of the canonical identities, even for overlapping sets.
pub(crate) fn combine(left: &mut [bool], right: &[bool], op: Join) -> (ok: bool)
    ensures
        ok == (old(left).len() == right.len()),
        left.len() == old(left).len(),
        !ok ==> left@ == old(left)@,
        ok ==> forall|i:int| 0 <= i < right.len() ==>
            #[trigger] left@[i] == if op == Join::And {
                old(left)@[i] && right@[i]
            } else {
                old(left)@[i] || right@[i]
            },
{
    if left.len() != right.len() { return false; }
    let mut i = 0usize;
    while i < left.len()
        invariant
            i <= left.len() == right.len() == old(left).len(),
            forall|j:int| i <= j < right.len() ==> #[trigger] left@[j] == old(left)@[j],
            forall|j:int| 0 <= j < i ==> #[trigger] left@[j] ==
                if op == Join::And { old(left)@[j] && right@[j] }
                else { old(left)@[j] || right@[j] },
        decreases left.len() - i,
    {
        left[i] = match op {
            Join::And => left[i] && right[i],
            Join::Or => left[i] || right[i],
        };
        i += 1;
    }
    true
}

/// The archive reads a regular command executable by its owner.
pub fn package_source(regular: bool, mode: u32, size: u64) -> (ok: bool)
    ensures ok == (regular && (mode & 0o100u32) != 0 && size > 0),
{
    regular && (mode & 0o100u32) != 0 && size > 0
}

/// The bounded reader must consume the entire original file. The caller
/// supplies lowercase SHA-256 over exactly the bytes sent to the archive.
pub fn package_matches(
    remaining: u64, initial: u64, final_size: u64, digest: &[u8], expected: &[u8],
) -> (ok: bool)
    ensures ok == (remaining == 0 && initial == final_size &&
        digest.len() == 64 && digest@ == expected@),
{
    remaining == 0 && initial == final_size && digest.len() == 64 && same_bytes(digest, expected)
}

pub fn package_mode(name: &[u8]) -> (mode: Option<u32>)
    ensures mode == if name@ == "trureturing-admission".spec_bytes() {
        Some(0o755u32)
    } else if name@ == "LICENSE".spec_bytes() {
        Some(0o644u32)
    } else {
        None
    },
{
    if same_bytes(name, "trureturing-admission".as_bytes()) {
        Some(0o755)
    } else if same_bytes(name, "LICENSE".as_bytes()) {
        Some(0o644)
    } else {
        None
    }
}
}
