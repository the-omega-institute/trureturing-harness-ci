//! Native project execution. Resolve the whole plan before starting a case.
use crate::platform::PinnedReferences;
pub use crate::policy::CaseResult;
use crate::policy::ReferenceForm;
use crate::{
    execution::{Identity, Outcome, Plan, Summary},
    policy::{self, Counts},
};
use architecture_checkout as checkout;
use architecture_cold_build as cold;
use architecture_copy_policy as copy;
use architecture_entries as entries;
use architecture_policy::dispatch::{self, Cardinality};
use architecture_remote_state as remote;
use architecture_source_graph as graph;
use architecture_type_census as census;
use check_fast_policy as fast;
use rustix::io::Errno;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use trx_writer::{FailureKind, Outcome as Export};

/// Resolved by the caller. Git must be a trusted absolute executable.
/// The issued Lean assembly is read only as authenticated metadata.
pub use cold::Inputs;

#[derive(Debug)]
pub struct Run {
    pub summary: Summary,
    /// Same order as the verified plan, with unmodified producer diagnostics.
    pub results: Vec<CaseResult>,
    pub directory: Option<PathBuf>,
}

/// The caller authenticates assemblies and supplies its ordered registered
/// source map. These are distinct from Git's freshly enumerated files.
#[derive(Clone, Copy)]
pub struct ProjectInputs<'a> {
    pub commands: Inputs<'a>,
    pub assemblies: &'a Path,
    pub registered: &'a [checkout::File],
}

#[derive(Clone, Copy)]
enum References<'a> {
    Authenticated {
        framework: &'a [crate::platform::Assembly<'a>],
        application: &'a [crate::platform::Assembly<'a>],
    },
    Pinned(PinnedReferences<'a>, ReferenceForm),
}

impl<'a> References<'a> {
    fn paths(self) -> impl Iterator<Item = &'a Path> {
        let (framework, application) = match self {
            Self::Authenticated {
                framework,
                application,
            } => (framework, application),
            Self::Pinned(pins, _) => (pins.framework.files, pins.application.files),
        };
        framework
            .iter()
            .chain(application)
            .map(|assembly| assembly.path)
    }

    fn public_types(self, assemblies: &Path) -> Result<Vec<String>, String> {
        match self {
            Self::Authenticated {
                framework,
                application,
            } => crate::platform::references(framework, application),
            Self::Pinned(pins, form) => pins.public_types(assemblies, form),
        }
    }
}

// Neither the public-only list nor an unpinned pair of views implements
// this adapter. Both views come from one successful pinned read.
struct CensusCatalog(crate::platform::ReferenceFacts);

impl graph::binding::CensusReferences for CensusCatalog {
    fn public_types(&self) -> &[String] {
        self.0.public_types()
    }

    fn occupied_roots(&self) -> &std::collections::BTreeSet<String> {
        self.0.occupied_roots()
    }

    fn public_interfaces(&self) -> Option<&std::collections::BTreeSet<String>> {
        Some(self.0.public_interfaces())
    }

    fn extension_facts(&self) -> Option<graph::binding::ExtensionFacts> {
        let facts = self.0.extension_facts().ok()?;
        Some(graph::binding::ExtensionFacts {
            string_comparison_ordinal: facts.string_comparison_ordinal,
            string_starts_with: facts.string_starts_with,
            immutable_enumerable: facts.immutable_enumerable,
            hash_set_read_only: facts.hash_set_read_only,
            string_comparer_ordinal: facts.string_comparer_ordinal,
            enumerable_select: facts.enumerable_select,
            immutable_select: facts.immutable_select,
            to_immutable_array: facts.to_immutable_array,
            to_hash_set: facts.to_hash_set,
        })
    }
}

impl ProjectInputs<'_> {
    fn inventory(self) -> Result<Vec<checkout::File>, CaseResult> {
        if !policy::can_query(true, self.commands.git.is_absolute()) {
            return Err(CaseResult::Error(
                "expected an absolute Git executable".into(),
            ));
        }
        crate::supervise(|signal| {
            checkout::Checkout {
                root: self.commands.checkout,
                git: self.commands.git,
                registered: self.registered,
            }
            .enumerate_cancellable(signal)
        })
        .map_err(Into::into)
    }

    fn census(self, pins: PinnedReferences<'_>, form: ReferenceForm) -> Row {
        let method = &census::METHOD;
        let result = self.inventory().map_or_else(
            |failure| failure,
            |files| {
                let selected: Vec<_> = files
                    .iter()
                    .map(|file| census::File {
                        relative_path: &file.relative_path,
                        full_path: &file.full_path,
                    })
                    .collect();
                method
                    .decide_graph_with(&selected, || {
                        pins.for_project(self.assemblies)?
                            .facts_as(form)
                            .map(CensusCatalog)
                    })
                    .into()
            },
        );
        Row {
            assembly: method.assembly,
            class_name: method.class_name,
            method_name: method.method_name,
            test_id: method.test_id,
            display_name: method.display_name(),
            result,
        }
    }

    fn entries(self, method: entries::Method, catalog: References<'_>) -> Row {
        let failed = |result| Row {
            assembly: architecture_policy::ASSEMBLY,
            class_name: method.class_name,
            method_name: method.method_name,
            test_id: method.test_id,
            display_name: format!("{}.{}", method.class_name, method.method_name),
            result,
        };
        let files = match self.inventory() {
            Ok(files) => files,
            Err(result) => return failed(result),
        };
        let selected: Vec<_> = files
            .iter()
            .map(|file| architecture_policy::File {
                relative_path: &file.relative_path,
                full_path: &file.full_path,
            })
            .collect();
        let observed = method.execute_with(&selected, || catalog.public_types(self.assemblies));
        Row {
            assembly: observed.assembly,
            class_name: observed.class_name,
            method_name: observed.method_name,
            test_id: observed.test_id,
            display_name: observed.display_name,
            result: match observed.outcome {
                entries::Outcome::Passed => CaseResult::Passed,
                entries::Outcome::Failed { kind, message } => policy_failure(kind, message),
                entries::Outcome::Error { message } => CaseResult::Error(message),
            },
        }
    }

    fn remote(self, method: remote::Case) -> Row {
        let observed = method.execute_with(|name| {
            let path = checkout::file_path(self.commands.checkout, self.registered, name)?;
            checkout::read_input(&path)
        });
        match observed {
            Ok(r) => Row {
                assembly: r.assembly,
                class_name: r.class_name,
                method_name: r.method_name,
                display_name: r.display_name,
                test_id: r.test_id,
                result: r.outcome.into(),
            },
            Err(error) => Row {
                assembly: method.assembly,
                class_name: method.class_name,
                method_name: method.method_name,
                display_name: method.display_name(),
                test_id: method.test_id,
                result: error.into(),
            },
        }
    }

    fn fast(self, method: fast::ArchitectureCase) -> Row {
        let case = method.case();
        let (assembly, class_name, method_name, test_id) = case.identity();
        let result = checkout::file_path(
            self.commands.checkout,
            self.registered,
            method.material().relative_path(),
        )
        .and_then(|path| checkout::read_input(&path));
        Row {
            assembly,
            class_name,
            method_name,
            test_id,
            display_name: format!("{class_name}.{method_name}"),
            result: match result {
                Err(error) => error.into(),
                Ok(raw) => case
                    .execute(&architecture_policy::decode_text(&raw))
                    .outcome
                    .into(),
            },
        }
    }

    fn invoke(self, method: dispatch::Producer, tables: Option<PinnedReferences<'_>>) -> Row {
        if !policy::can_query(method.uses_inventory(), self.commands.git.is_absolute()) {
            return Row::project(
                method,
                CaseResult::Error("expected an absolute Git executable".into()),
            );
        }
        let checkout = checkout::Checkout {
            root: self.commands.checkout,
            git: self.commands.git,
            registered: self.registered,
        };
        let registered: Vec<_> = self
            .registered
            .iter()
            .map(|f| architecture_policy::File {
                relative_path: &f.relative_path,
                full_path: &f.full_path,
            })
            .collect();
        let context = dispatch::Context {
            checkout: checkout.root,
            assemblies: self.assemblies,
            registered: &registered,
        };
        let result = if let (dispatch::Producer::Assembly(check), Some(pins)) = (method, tables) {
            let bytes = match pins.application_tables(self.assemblies, check.owner()) {
                Err(error) => return Row::project(method, CaseResult::Error(error)),
                Ok(bytes) => bytes,
            };
            check.execute_metadata_with(&bytes, || {
                checkout::file_path(
                    checkout.root,
                    checkout.registered,
                    check.paired_project().expect("paired dependency lookup"),
                )
            })
        } else {
            method.invoke(
                context,
                |query| {
                    use dispatch::Query;
                    let files = crate::supervise(|signal| match query {
                        Query::Current => checkout.enumerate_cancellable(signal),
                        Query::DeclaredTests => {
                            checkout.enumerate_declared_cancellable("tools/tests", signal)
                        }
                        Query::DeclaredD5 => checkout.enumerate_declared_cancellable("D5", signal),
                        Query::Tracked => checkout.enumerate_tracked_cancellable(signal),
                    })?;
                    Ok(files
                        .into_iter()
                        .map(|f| (f.relative_path, f.full_path))
                        .collect())
                },
                |name| checkout::file_path(checkout.root, checkout.registered, name),
            )
        };
        match result {
            Ok(r) => Row {
                assembly: r.assembly,
                class_name: r.class_name,
                method_name: r.method_name,
                display_name: r.display_name,
                test_id: r.test_id,
                result: match r.outcome {
                    architecture_policy::Outcome::Passed => CaseResult::Passed,
                    architecture_policy::Outcome::Failed { kind, message } => {
                        policy_failure(kind, message)
                    }
                },
            },
            Err(error) => Row::project(method, error.into()),
        }
    }
}

impl From<census::Outcome> for CaseResult {
    fn from(outcome: census::Outcome) -> Self {
        use policy::{CensusFailure, census_failure};
        match outcome {
            census::Outcome::Passed => Self::Passed,
            census::Outcome::Failed {
                kind: census::FailureKind::Assertion,
                message,
            } => census_failure(CensusFailure::Finding, message),
            census::Outcome::Failed {
                kind: census::FailureKind::InvalidOperation,
                message,
            } => census_failure(
                CensusFailure::Source,
                format!("System.InvalidOperationException : {message}"),
            ),
            census::Outcome::Error { message } => {
                census_failure(CensusFailure::Incomplete, message)
            }
        }
    }
}

impl From<checkout::Failure> for CaseResult {
    fn from(error: checkout::Failure) -> Self {
        use checkout::FailureKind as Kind;
        let detail = error.message;
        match error.kind {
            Kind::Argument => Self::Argument(format!("System.ArgumentException : {detail}")),
            Kind::DirectoryNotFound => {
                Self::DirectoryNotFound(format!("System.IO.DirectoryNotFoundException : {detail}"))
            }
            Kind::FileNotFound => {
                Self::FileNotFound(format!("System.IO.FileNotFoundException : {detail}"))
            }
            Kind::UnauthorizedAccess => {
                Self::UnauthorizedAccess(format!("System.UnauthorizedAccessException : {detail}"))
            }
            Kind::Io => Self::Io(format!("System.IO.IOException : {detail}")),
            Kind::InvalidData => {
                Self::InvalidData(format!("System.IO.InvalidDataException : {detail}"))
            }
            Kind::Json => Self::Json(format!("System.Text.Json.JsonReaderException : {detail}")),
            Kind::KeyNotFound => Self::KeyNotFound(format!(
                "System.Collections.Generic.KeyNotFoundException : {detail}"
            )),
            Kind::DecoderFallback => {
                Self::DecoderFallback(format!("System.Text.DecoderFallbackException : {detail}"))
            }
            Kind::InvalidOperation => {
                Self::InvalidOperation(format!("System.InvalidOperationException : {detail}"))
            }
            Kind::Timeout => Self::InventoryTimeout(format!("System.TimeoutException : {detail}")),
            Kind::Process => {
                Self::LaunchFailed(format!("System.ComponentModel.Win32Exception : {detail}"))
            }
        }
    }
}

fn policy_failure(kind: architecture_policy::FailureKind, message: String) -> CaseResult {
    use architecture_policy::FailureKind as Kind;
    match kind {
        Kind::Assertion => CaseResult::Assertion(message),
        Kind::InvalidOperation => {
            CaseResult::InvalidOperation(format!("System.InvalidOperationException : {message}"))
        }
        Kind::ArgumentOutOfRange => CaseResult::ArgumentOutOfRange(message),
        Kind::UnsupportedSyntax => CaseResult::UnsupportedSyntax(message),
    }
}

impl From<fast::Outcome> for CaseResult {
    fn from(outcome: fast::Outcome) -> Self {
        use fast::FailureKind as Kind;
        match outcome {
            fast::Outcome::Passed => Self::Passed,
            fast::Outcome::Failed { kind, message } => match kind {
                Kind::Assertion => Self::Assertion(message),
                // This producer supplies the full exception, including the type.
                Kind::InvalidOperation => Self::InvalidOperation(message),
                Kind::ArgumentOutOfRange => Self::ArgumentOutOfRange(message),
                Kind::UnsupportedSyntax => Self::UnsupportedSyntax(message),
            },
        }
    }
}

impl From<remote::Outcome> for CaseResult {
    fn from(outcome: remote::Outcome) -> Self {
        use remote::FailureKind as Kind;
        match outcome {
            remote::Outcome::Passed => Self::Passed,
            remote::Outcome::Failed { kind, message } => match kind {
                Kind::Assertion => Self::Assertion(message),
                Kind::InvalidOperation => Self::InvalidOperation(message),
                Kind::ArgumentOutOfRange => Self::ArgumentOutOfRange(message),
                Kind::UnsupportedSyntax => Self::UnsupportedSyntax(message),
            },
        }
    }
}

impl From<graph::Outcome> for CaseResult {
    fn from(outcome: graph::Outcome) -> Self {
        match outcome {
            graph::Outcome::Passed => Self::Passed,
            graph::Outcome::Failed { kind, message } => match kind {
                graph::FailureKind::Assertion => Self::Assertion(message),
                graph::FailureKind::UnsupportedSyntax => Self::UnsupportedSyntax(message),
            },
        }
    }
}

impl From<cold::TypedOutcome> for CaseResult {
    fn from(outcome: cold::TypedOutcome) -> Self {
        match outcome {
            cold::TypedOutcome::Standard(value) => value.into(),
            cold::TypedOutcome::DecoderFallback { message } => Self::DecoderFallback(message),
        }
    }
}

#[derive(Clone, Copy)]
enum Case<'a> {
    Census(ProjectInputs<'a>, PinnedReferences<'a>, ReferenceForm),
    Entries(entries::Method, ProjectInputs<'a>, References<'a>),
    Fast(fast::ArchitectureCase, ProjectInputs<'a>),
    Graph(graph::Method),
    Remote(remote::Case, ProjectInputs<'a>),
    Project(dispatch::Producer, ProjectInputs<'a>),
    Copy(copy::Case),
    Cold(cold::Case),
}

impl Case<'_> {
    fn id(self) -> &'static str {
        match self {
            Self::Fast(method, _) => method.case().test_id(),
            Self::Census(..) => census::METHOD.test_id,
            Self::Entries(method, ..) => method.test_id,
            Self::Graph(method) => method.test_id(),
            Self::Remote(method, _) => method.test_id,
            Self::Project(method, _) => method.identity().2,
            Self::Copy(c) => c.test_id(),
            Self::Cold(c) => c.test_id(),
        }
    }

    fn execute(self, inputs: Inputs<'_>, tables: Option<PinnedReferences<'_>>) -> Row {
        match self {
            Self::Fast(method, context) => context.fast(method),
            Self::Remote(method, context) => context.remote(method),
            Self::Census(context, pins, form) => context.census(pins, form),
            Self::Entries(method, context, catalog) => context.entries(method, catalog),
            Self::Graph(method) => {
                let r = method.execute();
                Row {
                    assembly: r.assembly,
                    class_name: r.class_name,
                    method_name: r.method_name,
                    display_name: r.display_name,
                    test_id: r.test_id,
                    result: r.outcome.into(),
                }
            }
            Self::Project(method, context) => context.invoke(method, tables),
            Self::Copy(case) => {
                let r = crate::supervise(|signal| {
                    case.execute_cancellable(
                        copy::Inputs {
                            checkout: inputs.checkout,
                            git: inputs.git,
                        },
                        signal,
                    )
                });
                Row {
                    assembly: r.assembly,
                    class_name: r.class_name,
                    method_name: r.method_name,
                    display_name: r.display_name,
                    test_id: r.test_id,
                    result: r.outcome.into(),
                }
            }
            Self::Cold(case) => {
                let r = if tables.is_some() && matches!(case, cold::Case::Budget) {
                    let data = checkout::read_input(inputs.lean_assembly)
                        .map_err(|e| e.to_string())
                        .and_then(crate::installed::verify_budget);
                    cold::budget_from_metadata(data.as_deref().map_err(String::as_str))
                } else if matches!(case, cold::Case::Candidate) {
                    crate::supervise(|signal| case.execute_typed_cancellable(inputs, signal))
                } else {
                    case.execute_typed(inputs)
                };
                Row {
                    assembly: r.assembly,
                    class_name: r.class_name,
                    method_name: r.method_name,
                    display_name: r.display_name,
                    test_id: r.test_id,
                    result: r.outcome.into(),
                }
            }
        }
    }
}

impl From<copy::Outcome> for CaseResult {
    fn from(result: copy::Outcome) -> Self {
        match result {
            copy::Outcome::Passed => Self::Passed,
            copy::Outcome::Error { message } => Self::Error(message),
            copy::Outcome::LaunchFailed { message } => Self::LaunchFailed(message),
            copy::Outcome::Skipped { message } => Self::HangGuard(message),
            copy::Outcome::Failed { kind, message } => match kind {
                copy::FailureKind::Assertion => Self::Assertion(message),
                copy::FailureKind::AssertTrueWithMessage => Self::AssertTrueWithMessage(message),
                copy::FailureKind::InvalidOperation => Self::InvalidOperation(message),
            },
        }
    }
}

impl From<cold::Outcome> for CaseResult {
    fn from(result: cold::Outcome) -> Self {
        match result {
            cold::Outcome::Passed => Self::Passed,
            cold::Outcome::Error { message } => Self::Error(message),
            cold::Outcome::LaunchFailed { message } => Self::LaunchFailed(message),
            cold::Outcome::InventoryTimeout { message } => Self::InventoryTimeout(message),
            cold::Outcome::Skipped { message } => Self::HangGuard(message),
            cold::Outcome::Failed { kind, message } => policy_failure(kind, message),
        }
    }
}

impl CaseResult {
    fn export(&self) -> Export {
        let (kind, message) = match self {
            Self::Passed => return Export::Passed,
            Self::Error(message) => {
                return Export::Error {
                    message: message.clone(),
                };
            }
            Self::Assertion(s) => (FailureKind::Assertion, s),
            Self::AssertTrueWithMessage(s) => (FailureKind::AssertTrueWithMessage, s),
            Self::LaunchFailed(s) => (FailureKind::Win32Exception, s),
            Self::InventoryTimeout(s) => (FailureKind::TimeoutException, s),
            Self::Argument(s) => (FailureKind::Argument, s),
            Self::DirectoryNotFound(s) => (FailureKind::DirectoryNotFound, s),
            Self::FileNotFound(s) => (FailureKind::FileNotFound, s),
            Self::UnauthorizedAccess(s) => (FailureKind::UnauthorizedAccess, s),
            Self::Io(s) => (FailureKind::Io, s),
            Self::InvalidData(s) => (FailureKind::InvalidData, s),
            Self::Json(s) => (FailureKind::Json, s),
            Self::KeyNotFound(s) => (FailureKind::KeyNotFound, s),
            Self::DecoderFallback(s) => (FailureKind::DecoderFallback, s),
            Self::InvalidOperation(s) => (FailureKind::InvalidOperation, s),
            Self::ArgumentOutOfRange(s) => (FailureKind::ArgumentOutOfRange, s),
            Self::UnsupportedSyntax(s) => (FailureKind::UnsupportedSyntax, s),
            Self::HangGuard(s) => (FailureKind::SkipException, s),
        };
        Export::Failed {
            kind,
            message: message.clone(),
        }
    }
}

struct Row {
    assembly: &'static str,
    class_name: &'static str,
    method_name: &'static str,
    display_name: String,
    test_id: &'static str,
    result: CaseResult,
}

impl Row {
    fn project(method: dispatch::Producer, result: CaseResult) -> Self {
        let (class_name, method_name, test_id) = method.identity();
        Self {
            assembly: architecture_policy::ASSEMBLY,
            class_name,
            method_name,
            test_id,
            display_name: format!("{class_name}.{method_name}"),
            result,
        }
    }

    fn identity(&self) -> Identity<'_> {
        Identity {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: &self.display_name,
            test_id: self.test_id,
        }
    }

    fn export(&self) -> trx_writer::Observation<'static> {
        trx_writer::Observation {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: self.display_name.clone(),
            test_id: self.test_id,
            outcome: self.result.export(),
            output: Default::default(),
        }
    }
}

// Compare unresolved components relative to the same physical directory.
// Expanding aliases into an absolute path can exceed the syscall limit even
// though the kernel can still traverse the original checkout spelling.
struct Missing {
    parent: fs::Metadata,
    tail: PathBuf,
}

pub(crate) fn directory_flags() -> rustix::fs::OFlags {
    use rustix::fs::OFlags;

    // Directory search must work without permission to list entries.
    #[cfg(target_os = "linux")]
    let search = OFlags::PATH;
    #[cfg(target_os = "macos")]
    let search = OFlags::from_bits_retain(libc::O_SEARCH as _);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let search = OFlags::RDONLY;
    search | OFlags::CLOEXEC | OFlags::DIRECTORY
}

fn first_missing(input: &Path) -> io::Result<Missing> {
    use rustix::fs::{CWD, Mode, openat, readlinkat};
    use std::os::unix::ffi::OsStringExt;
    use std::path::Component;

    let flags = directory_flags();
    let mut parent = openat(CWD, "/", flags, Mode::empty())?;
    let mut path = std::path::absolute(input)?;
    'resolve: loop {
        let mut parts = path.components();
        while let Some(part) = parts.next() {
            let name = part.as_os_str();
            match openat(&parent, name, flags, Mode::empty()) {
                Ok(dir) => {
                    parent = dir;
                    continue;
                }
                Err(Errno::NOENT) => {}
                Err(err) => return Err(err.into()),
            }
            match readlinkat(&parent, name, Vec::new()) {
                Ok(target) => {
                    // A dangling checkout link may point at the proposed
                    // destination. A leading root resets the directory.
                    let target = std::ffi::OsString::from_vec(target.into_bytes());
                    path = PathBuf::from(target).join(parts.as_path());
                    continue 'resolve;
                }
                Err(Errno::NOENT) => {}
                Err(err) => return Err(err.into()),
            }
            let mut tail = PathBuf::from(name);
            for part in parts {
                if part == Component::ParentDir {
                    // Git must reach this directory before traversing '..'.
                    break;
                }
                tail.push(part);
            }
            return Ok(Missing {
                parent: fs::File::from(parent).metadata()?,
                tail,
            });
        }
        return Err(io::Error::other("directory changed during report planning"));
    }
}

// Only a missing directory can be supplied by creating the output tree.
// A regular file before "..", for example, blocks OS traversal but does
// not block lexical checkout lookup. Leave that failure to the producer.
enum Lookup {
    Direct,
    Canonical,
}

fn missing_directory(input: &Path, lookup: Lookup) -> io::Result<Option<Missing>> {
    // Creating a directory can never make an empty pathname resolve.
    if input.as_os_str().is_empty() {
        return Ok(None);
    }
    // Use the same operation as the producer. A direct stat can fail with
    // ENAMETOOLONG even when canonicalize reaches a missing component.
    let result = match lookup {
        Lookup::Direct => fs::metadata(input).map(drop),
        Lookup::Canonical => input.canonicalize().map(drop),
    };
    match result {
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e)
            if matches!(
                Errno::from_io_error(&e),
                Some(
                    Errno::NOTDIR | Errno::ACCESS | Errno::PERM | Errno::LOOP | Errno::NAMETOOLONG
                )
            ) || e.kind() == io::ErrorKind::InvalidInput =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    }

    first_missing(input).map(Some)
}

impl Missing {
    fn under(&self, directory: &fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;

        policy::same_parent(
            self.parent.dev(),
            self.parent.ino(),
            directory.dev(),
            directory.ino(),
        )
    }
}

fn supplies_missing_directory(output: &Path, input: &Path, lookup: Lookup) -> io::Result<bool> {
    let Some(source) = missing_directory(input, lookup)? else {
        return Ok(false);
    };
    plans_directory(output, |dir, tail| tail == source.tail && source.under(dir))
}

// A filter can exclude both manifests. Reserve the member namespace by
// directory identity so a later installation can restore missing tables
// even when the output goes through an alias or leaves the group via "..".
pub(crate) fn conflicts_with_member(output: &Path, group: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;

    let group = checkout::probe_root(group).map_err(io::Error::other)?;
    let root = match fs::metadata(&group) {
        Ok(meta) if meta.is_dir() => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return supplies_missing_directory(output, &group, Lookup::Direct);
        }
        Ok(_) => return Ok(false),
        Err(e)
            if matches!(
                Errno::from_io_error(&e),
                Some(
                    Errno::NOTDIR | Errno::ACCESS | Errno::PERM | Errno::LOOP | Errno::NAMETOOLONG
                )
            ) =>
        {
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    plans_directory(output, |parent, tail| {
        let member = tail
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ecma335"));
        policy::member_conflict(
            policy::same_parent(root.dev(), root.ino(), parent.dev(), parent.ino()),
            tail.parent() == Some(Path::new("")),
            member,
        )
    })
}

fn plans_directory(
    output: &Path,
    conflict: impl Fn(&fs::Metadata, &Path) -> bool,
) -> io::Result<bool> {
    use policy::DirectoryStep;
    use rustix::fs::{CWD, Mode, openat, readlinkat};
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let flags = directory_flags();
    let mut parent = fs::File::from(openat(CWD, "/", flags, Mode::empty())?);
    let mut tail = PathBuf::new();
    let mut planned: Vec<Missing> = Vec::new();
    let mut pending: Vec<_> = std::path::absolute(output)?
        .components()
        .rev()
        .map(|part| (part.as_os_str().to_owned(), true))
        .collect();
    let mut expansions = 0;

    // Walk create_dir_all in order without touching the filesystem.
    // A planned branch remains reachable even after '..' leaves it.
    while let Some((name, may_create)) = pending.pop() {
        if tail.as_os_str().is_empty() {
            match openat(&parent, &name, flags, Mode::empty()) {
                Ok(dir) => {
                    parent = dir.into();
                    continue;
                }
                Err(Errno::NOENT) => {}
                Err(err) => return Err(err.into()),
            }
            match readlinkat(&parent, &name, Vec::new()) {
                Err(Errno::NOENT) => {}
                Err(err) => return Err(err.into()),
                Ok(target) => {
                    // The kernel cannot follow links through a directory
                    // that only exists in the plan. Bound newly exposed cycles.
                    expansions += 1;
                    if expansions > 40 {
                        return Err(Errno::LOOP.into());
                    }
                    let target = PathBuf::from(OsString::from_vec(target.into_bytes()));
                    pending.extend(
                        target
                            .components()
                            .rev()
                            .map(|part| (part.as_os_str().to_owned(), false)),
                    );
                    continue;
                }
            }
        } else if name == ".." {
            tail.pop();
            continue;
        }

        tail.push(name);
        let directory = parent.metadata()?;
        let collision = conflict(&directory, &tail);
        let supplied = !may_create
            && planned
                .iter()
                .any(|branch| branch.tail.starts_with(&tail) && branch.under(&directory));
        match policy::directory_step(collision, may_create, supplied) {
            DirectoryStep::Protect => return Ok(true),
            DirectoryStep::Dangling => {
                return Err(io::Error::other("dangling link in report destination"));
            }
            DirectoryStep::Traverse => {}
        }
        // An ascent is the only way out of the virtual suffix. Remember
        // its deepest directory, which also accounts for every prefix.
        if may_create && pending.last().is_some_and(|(next, _)| next == "..") {
            planned.push(Missing {
                parent: directory,
                tail: tail.clone(),
            });
        }
    }
    Ok(false)
}

// Protect the path the regular-file reader actually uses. An empty
// spelling stays unresolved, regardless of what the export creates.
pub(crate) fn conflicts_with_file(output: &Path, input: &Path) -> io::Result<bool> {
    if input.as_os_str().is_empty() {
        return Ok(false);
    }
    let path = checkout::probe_root(input).map_err(io::Error::other)?;
    let parent = path.parent().unwrap_or(&path);
    Ok(policy::file_conflict(
        supplies_missing_directory(output, parent, Lookup::Direct)?,
        supplies_missing_directory(output, &path, Lookup::Direct)?,
    ))
}

fn guard_export(
    output: &Path,
    inputs: Inputs<'_>,
    selected: &[Case<'_>],
    tables: Option<PinnedReferences<'_>>,
) -> io::Result<()> {
    let input = inputs.checkout;
    if output.is_dir() {
        return Ok(());
    }
    // Filters may change between attempts. A file-only invocation must not
    // create a directory that a later copy or cold-build case requires.
    let mut project = selected.iter().any(|case| {
        matches!(
            case,
            Case::Project(..) | Case::Fast(..) | Case::Entries(..) | Case::Census(..)
        )
    });
    for case in selected {
        let inventory = match *case {
            Case::Project(dispatch::Producer::Assembly(check), context) if tables.is_some() => {
                // Direct lookup may fall back to an unregistered checkout file.
                // Check the effective path before creating any report directories.
                if let Some(name) = check.paired_project()
                    && let Ok(path) = checkout::file_path(input, context.registered, name)
                    && conflicts_with_file(output, &path)?
                {
                    return Err(io::Error::other(
                        "report would create a paired project input path",
                    ));
                }
                tables.map(|pins| (context, References::Pinned(pins, ReferenceForm::Tables)))
            }
            Case::Cold(cold::Case::Budget) if tables.is_some() => {
                if conflicts_with_file(output, inputs.lean_assembly)? {
                    return Err(io::Error::other(
                        "report would create the budget input path",
                    ));
                }
                None
            }
            Case::Entries(_, context, catalog) => Some((context, catalog)),
            Case::Census(context, pins, form) => Some((context, References::Pinned(pins, form))),
            _ => None,
        };
        if let Some((context, catalog)) = inventory {
            // A later invocation can select a registered fallback even if
            // a working copy or an earlier failure masks it on this run.
            let sources = context
                .registered
                .iter()
                .map(|file| file.full_path.as_path());
            let libraries = catalog.paths();
            for path in sources.chain(libraries) {
                if conflicts_with_file(output, path)? {
                    return Err(io::Error::other(
                        "report would create an inventory input path",
                    ));
                }
            }
        }
        if let Case::Remote(method, context) = case
            && let Some(name) = method.required_path()
        {
            project = true;
            // On a missing fallback root, preserve the timed producer's
            // error unless this export would supply that root.
            if let Ok(path) = checkout::file_path(input, context.registered, name)
                && conflicts_with_file(output, &path)?
            {
                return Err(io::Error::other(
                    "report would create a remote-state input path",
                ));
            }
        }
    }
    let copy = selected.iter().any(|case| matches!(case, Case::Copy(_)));
    let cold = selected
        .iter()
        .any(|case| matches!(case, Case::Cold(cold::Case::Candidate)));
    if !policy::protect_roots(project, copy, cold) {
        return Ok(());
    }
    guard_roots(output, input, &std::env::temp_dir())
}

fn guard_roots(output: &Path, input: &Path, temp: &Path) -> io::Result<()> {
    let working = supplies_missing_directory(output, input, Lookup::Direct)?;
    let canonical = supplies_missing_directory(output, input, Lookup::Canonical)?;
    let scratch = supplies_missing_directory(output, temp, Lookup::Canonical)?;
    let lookup = if input.as_os_str().is_empty() {
        // A registered file can be read without any checkout. There is
        // no lexical path to protect, but the scratch check still applies.
        false
    } else {
        let base = checkout::probe_root(input).map_err(io::Error::other)?;
        // Path equality collapses repeated separators and dot components.
        // The original lookup can be overlong while the lexical one fits.
        base.as_os_str() != input.as_os_str()
            && supplies_missing_directory(output, &base, Lookup::Direct)?
    };
    if !policy::export_allowed(working, lookup, canonical, scratch) {
        let message = if scratch {
            "report would create the missing fixture directory"
        } else {
            "report would create the missing checkout"
        };
        return Err(io::Error::other(message));
    }
    Ok(())
}

/// Run a complete selection of supported Git and cold-build cases. Calling
/// with an empty or unsupported plan cannot run a partial suite. A nonempty
/// export root requests a fresh invocation directory for this call alone.
pub fn execute(plan: &Plan, inputs: Inputs<'_>, export_root: Option<&Path>) -> io::Result<Run> {
    execute_plan(plan, inputs, None, None, export_root)
}

/// Run an arbitrary selection of supported file, graph, copy, and cold-build rows.
/// Resolve every UUID before opening a file, running Git or creating output.
pub fn execute_project(
    plan: &Plan,
    inputs: ProjectInputs<'_>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    execute_plan(plan, inputs.commands, Some(inputs), None, export_root)
}

/// Include the executable inventory. The caller authenticates both manifests
/// against the selected runtime and release. Open their files only for this
/// row, after reading its project inputs and before binding its sources.
pub fn execute_referenced(
    plan: &Plan,
    inputs: ProjectInputs<'_>,
    framework: &[crate::platform::Assembly<'_>],
    application: &[crate::platform::Assembly<'_>],
    export_root: Option<&Path>,
) -> io::Result<Run> {
    execute_plan(
        plan,
        inputs.commands,
        Some(inputs),
        Some(References::Authenticated {
            framework,
            application,
        }),
        export_root,
    )
}

/// Run all 53 rows or a filtered plan. The executable inventory and type
/// census each acquire fresh pinned references after their own source reads.
/// Other rows do not require a reference manifest.
pub fn execute_pinned(
    plan: &Plan,
    inputs: ProjectInputs<'_>,
    references: crate::platform::PinnedReferences<'_>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    execute_plan(
        plan,
        inputs.commands,
        Some(inputs),
        Some(References::Pinned(references, ReferenceForm::Image)),
        export_root,
    )
}

/// Run a plan on authenticated metadata without deploying any managed
/// image. Supply the complete ordered tables manifests and the issued
/// Lean budget tables in the command inputs. Each path ends in .ecma335.
pub fn execute_metadata(
    plan: &Plan,
    inputs: ProjectInputs<'_>,
    references: PinnedReferences<'_>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    execute_plan(
        plan,
        inputs.commands,
        Some(inputs),
        Some(References::Pinned(references, ReferenceForm::Tables)),
        export_root,
    )
}

fn execute_plan(
    plan: &Plan,
    inputs: Inputs<'_>,
    project: Option<ProjectInputs<'_>>,
    references: Option<References<'_>>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    let mut table: Vec<_> = copy::CASES
        .into_iter()
        .map(Case::Copy)
        .chain(cold::CASES.into_iter().map(Case::Cold))
        .collect();
    if let Some(source) = project {
        table.extend(dispatch::producers().map(|method| Case::Project(method, source)));
        table.extend(fast::ARCHITECTURE.map(|method| Case::Fast(method, source)));
        table.extend(graph::METHODS.map(Case::Graph));
        if let Some(catalog) = references {
            if let References::Pinned(pins, form) = catalog {
                table.push(Case::Census(source, pins, form));
            }
            table.extend(entries::METHODS.map(|method| Case::Entries(method, source, catalog)));
        }
        table.extend(remote::CASES.map(|method| Case::Remote(method, source)));
    }
    let keys: Vec<_> = table.iter().map(|case| case.id()).collect();
    let mut selected = Vec::with_capacity(plan.cases().len());
    for id in plan.cases() {
        let Cardinality::One(index) = dispatch::resolve(&keys, id.test_id) else {
            return Err(io::Error::other(format!(
                "expected one producer for {}",
                id.test_id
            )));
        };
        if let Case::Remote(method, _) = table[index]
            && !policy::valid_remote_input(
                id.test_id.as_bytes(),
                method.required_path().map(str::as_bytes),
            )
        {
            return Err(io::Error::other(format!(
                "unexpected remote-state input for {}",
                id.test_id
            )));
        }
        if !policy::entry_route(
            id.test_id.as_bytes(),
            matches!(table[index], Case::Entries(..)),
        ) {
            return Err(io::Error::other("unexpected executable inventory producer"));
        }
        if !policy::census_route(
            id.test_id.as_bytes(),
            matches!(table[index], Case::Census(..)),
            matches!(references, Some(References::Pinned(..))),
        ) {
            return Err(io::Error::other(
                "unexpected production type census producer",
            ));
        }
        selected.push(table[index]);
    }
    let tables = match references {
        Some(References::Pinned(pins, ReferenceForm::Tables)) => Some(pins),
        _ => None,
    };
    if let Some(root) = export_root.filter(|p| !p.as_os_str().is_empty()) {
        guard_export(root, inputs, &selected, tables)?;
    }
    run(
        plan,
        selected
            .into_iter()
            .map(|case| move || case.execute(inputs, tables)),
        export_root,
    )
}

fn run(
    plan: &Plan,
    calls: impl Iterator<Item = impl FnOnce() -> Row>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    let selected = plan.cases().len();
    if selected == 0 {
        return Err(io::Error::other("empty architecture test selection"));
    }
    let mut export = match export_root.filter(|p| !p.as_os_str().is_empty()) {
        None => None,
        Some(root) => Some((trx_writer::Run::start(selected)?, root)),
    };
    let mut execution = plan.start();
    let mut counts = Counts::default();
    let mut results = Vec::with_capacity(selected);
    for call in calls {
        let row = if let Some((writer, _)) = &mut export {
            let mut observed = None;
            writer.execute(|| {
                let row = call();
                let observation = row.export();
                observed = Some(row);
                observation
            })?;
            observed.ok_or_else(|| io::Error::other("missing timed observation"))?
        } else {
            call()
        };
        let verdict = row.result.verdict();
        execution.record(row.identity(), verdict);
        match verdict {
            Outcome::Passed => counts.passed += 1,
            Outcome::Failed => counts.failed += 1,
            Outcome::Error => counts.errors += 1,
            Outcome::Skipped => return Err(io::Error::other("unexpected unresolved skip")),
        }
        results.push(row.result);
    }
    let summary = execution
        .finish()
        .ok_or_else(|| io::Error::other("incomplete or mismatched architecture execution"))?;
    // Recording times is in-memory. Filesystem changes must follow every
    // observation, including Git's enumeration of untracked paths.
    let directory = if let Some((writer, root)) = export {
        fs::create_dir_all(root)?;
        let dir = tempfile::Builder::new()
            .prefix("invocation.")
            .tempdir_in(root)?;
        let report = writer.finish(dir.path())?;
        let actual = Counts {
            passed: report.passed,
            failed: report.failed,
            errors: report.error,
        };
        if !policy::matches_export(&counts, &actual, selected, report.total) {
            return Err(io::Error::other(
                "architecture export summary disagrees with execution",
            ));
        }
        Some(dir.keep())
    } else {
        None
    };
    Ok(Run {
        summary,
        results,
        directory,
    })
}

#[cfg(test)]
#[path = "../tests/unit/native.rs"]
mod tests;
