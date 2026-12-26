# Architecture test project

This component implements one canonical host `make test-project` path. Git must be executable on the caller's PATH. Both command forms
select tests from the native Rust plan and run them on the invoking checkout.

```sh
trureturing-admission project-test tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj
trureturing-admission project-test --built-assembly /path/to/StrataLint.ArchitectureTests.dll --filter 'FullyQualifiedName~TestProjectTopologyPolicyTests'
```

The second form authenticates three files from the
[prepared #459 release](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459).
Provide the original DLL, `.deps.json` and `.runtimeconfig.json` in one
directory. The runner checks the filenames and complete file digests.
It rejects incomplete inputs, symbolic link leaves and unknown builds.
It never loads the assembly. Only this explicit form requires the files.

Both forms accept one optional nonempty filter. A successful command
reports the distinct executed method count and the case count on stdout.
An assertion failure returns 1. An input or execution error that prevents
a decision returns 2. The summary identifies native execution by default.

Set `TEST_RESULTS_DIRECTORY` to a nonempty directory path to request
`invocation.*/canonical.trx`. With export enabled the success line reports
`evidence=trx`. The report identifies the logical assembly. A qualified
method name or a report path does not assert that a DLL ran. A valid
filter matching no cases returns 2 and produces an empty report only
when requested. A publication failure cannot yield success.

## Native execution library

The Rust library in
[execution.rs](src/execution.rs) accepts a filter predicate over 53
canonical case identities. Its catalog contains the assembly stem, class,
method, display name and test UUID. The fixture in
[execution tests](tests/execution.rs) checks the SHA-256 of both ordered and sorted
five-field, tab-delimited UTF-8 records with LF terminators.

Use [`Plan::from_filter`](src/filter.rs) to select rows before execution.
An absent filter selects the full catalog. A bare value searches
`FullyQualifiedName` (class and method). Use `DisplayName` for theory
arguments. None of these cases has traits. An unknown property has no
values, so only negative comparisons match. Operators `=`, `!=`, `~`
and `!~` compare for equality or substring without case distinctions.
The catalog uses ASCII and uncased middle dots. Backslash quotes a
backslash or one of `()&|=!~`. Parentheses group expressions. Conjunction
`&` binds more tightly than disjunction `|`. Evaluate groups on explicit
stacks. Once reduction succeeds, a leading disjunction with only
`!=` comparisons and `|` joins fails VSTest fast-filter construction.
A later conjunction or different comparison disables that shortcut.
A syntax or construction error returns `FilterError`. A valid empty selection
returns an empty plan.

Call `Plan::select` for a custom predicate and `Plan::start` once
per invocation. Execute the cases in plan order. Pass the identity and
outcome returned by each implementation to `Execution::record`. An
unexpected identity invalidates that invocation permanently. Treat
`finish()` returning `None` as infrastructure failure, including for an
empty selection or missing result.

A complete run counts executed cases and distinct executed methods
separately. Errors have exit 2. An assertion failure has exit 1 even if
another case hit a hang guard. An unresolved skip with no assertion
failure has exit 2. Every selected case must pass for exit 0.
Decisions use actual observations independently of XML export.

[`native::execute`](src/native.rs) supports the five worktree copy rows
and both cold-build facts. Supply a checkout, a trusted absolute Git path
and an authenticated Lean assembly for metadata. The caller selects the
plan. Empty plans or plans with any unsupported ID fail before any test
or report creation. The runner resolves each ID to one producer, runs
the selected cases in plan order and checks all five identity fields.

[`native::execute_project`](src/native.rs) also accepts the 21 checks in
[architecture-policy](../architecture-policy/README.md). Supply the
authenticated assembly directory and the ordered map of registered sources
alongside the command inputs. The runner also selects four independent
[check-fast assertions](../check-fast-policy/README.md), three
[source graph checks](../architecture-source-graph/README.md) and 16
[remote-state cases](../architecture-remote-state/README.md), for
51 cases from 45 methods.

[`native::execute_referenced`](src/native.rs) additionally runs the
[executable inventory](../architecture-entries/README.md), for 52 cases
from 46 methods. It does not accept a type census selection. Plans
containing an unsupported case fail as a whole.

Only [`native::execute_pinned`](src/native.rs) routes all 53 cases from 47
methods. It runs [the type census](../architecture-type-census/README.md)
on a fresh ordered file enumeration, including Blueprint. It reads the
selected sources before acquiring the reference facts in one pass.
Every selected case requires exactly one producer. The census uses
confirmed interface identities and extension relationships from that
selection. A missing binding contributes no reference. If any non-exempt
production type still needs a witness, an unresolved use produces an
Error even if the other 52 cases pass. The runner continues independent
cases, returns exit 2, and counts only completed outcomes
in its executed case and method totals. An exported TRX retains the Error
row. The graph still supports a subset of C# expressions.

Supply the two authenticated [assembly inventories](src/platform.rs) for
the exact selected framework and application. The caller establishes
completeness, provenance, paths and membership from the runtime and
release. A different build can preserve the display names while changing
module IDs and file digests. Never infer the reference set from adjacent
DLLs, test adapters or names mentioned in TypeRef records.

[`native::execute_metadata`](src/native.rs) runs the plan on metadata tables.
The issuer uses [the Rust extractor](../architecture-policy/src/dependencies/metadata.rs)
on each authenticated input. Each `.ecma335` file contains the table stream
and the strings, GUID and blob heaps. It excludes PE sections, executable
method bodies, resources and the user string heap. The issuer must verify
the provenance and redistribution terms for each input before release.

Use the ordered manifests below with the new basenames and file digests.
Supply the corresponding platform's Lean budget data in `lean_assembly`.
The budget reader checks the three allowed table digests. The issuer binds
the selected digest to the platform. The five dependency cases authenticate
the lists and read only their selected application file. Both censuses use
the full selection. A missing or invalid input cannot trigger PE lookup.
Verus checks digest equality and the format discriminator on supplied bytes.
The issuer, digest computation, extraction and table parsing remain trusted.

Use [`native::execute_pinned`](src/native.rs) for PE files. For either route supply
[`PinnedReferences`](src/platform.rs) with a separately authenticated
absolute installation root and SHA-256 pin for each group. The application
root must match `ProjectInputs.assemblies`. The caller selects both pins
from the same approved runtime and release and keeps the roots stable.
A digest computed from untrusted rows cannot authenticate those rows.

Each group's digest covers its own ordered UTF-8 rows, without a header
or BOM. Separate the following fields by a single tab and terminate every
row with LF, including the last.

1. The exact scope, `framework` or `application`
2. The file basename including its `.dll` or `.ecma335` extension
3. The assembly display identity with version, culture and public key token
4. The lowercase hyphenated MVID
5. The lowercase SHA-256 of the file

Reject empty fields, embedded NUL, tab, CR or LF, empty groups, duplicate
assembly names or MVIDs and paths other than the exact immediate child.
Verify both lists before reading either group's assemblies. Use regular
files and reject leaf symlinks. Call `PinnedReferences::facts` for the
census projections in one invocation. Verus proves field encoding,
the ordered prefix of rows fed to the hash and the pin and cardinality
decisions. The issuer, path and row extraction, distinct counts, hash
implementation, filesystem and metadata reader remain trusted.

The executable inventory separately enumerates Git and
registered files once, reads projects and selected sources, then checks
the reference bytes before binding. Every path must be absolute without
parent components. Each file must match the declared display identity,
MVID and SHA-256. For caller-authenticated lists only, identical repeated entries
within a group share one read. Conflicting entries stop binding. The sorted public top-level
definitions retain CLR arity. This projection does not establish the
absence of namespaces, nonpublic types or forwarded types.

For the census, the project passes a private adapter around the
`ReferenceFacts` obtained by one call to `PinnedReferences::facts`.
The adapter consumes `public_types()` and `occupied_roots()`. The same
object exposes `public_interfaces()`, the subset of public top-level
definitions marked as interfaces. Names retain the exact namespace,
case and CLR arity used in `public_types()`. A forwarded name alone
does not identify an interface. Implementation relationships require
separate evidence. All three views share one authenticated read of
each assembly.

`ReferenceFacts::extension_facts()` returns the supported framework
relationships for extension lookup. The reader resolves the signatures
against the authenticated framework definitions, assembly references
and forwarders during the same read. It checks the following facts.

- `ImmutableArray<T>` implements `IEnumerable<T>` and `HashSet<T>`
  implements `IReadOnlySet<T>` with the original type parameter. Neither
  implementation is byref-like.
- The public instance overloads of `String.StartsWith` have supported
  ordinary signatures. `StringComparison.Ordinal` is an enum constant.
  The static `StringComparer.Ordinal` getter returns a comparer that
  implements `IEqualityComparer<string>`. A public method named `Ordinal`
  on the declaring type prevents the corresponding value lookup.
- Both `Select` methods accept the one-argument selector. The reader
  checks their result types, the comparer overload of `ToHashSet` and
  the enumerable overload of `ToImmutableArray`, including extension
  markers and generic argument positions.

A missing relation or unsupported overload makes this query return
`Err`. The existing name, interface and root views remain available
when their own checks pass. The caller decides source applicability.
Verus checks signature equality, member eligibility, overload presence
and completeness on supplied facts. Metadata lookup, signature
construction and C# overload resolution are outside that proof.

Each top-level definition, including an inaccessible one, contributes
its first namespace segment or its global type name without CLR arity.
Names are case-sensitive. A forwarder occupies its declared root even
when its destination is outside the selection. Nested names contribute
no independent root. The reader checks their parent chains without
opening additional files.

An incomplete selection cannot justify a missing symbol. The caller
must include even assemblies with no public definitions. The full query
rejects empty root evidence, inconsistent exports, metadata deltas and
additional metadata-bearing modules. The graph must still check source
declarations, aliases and scope at the use site. The public-only
`platform::references` API remains independent of those extra checks.
Verus checks the supplied counts, public visibility and interface kind,
root classification, byte boundaries and export parent decisions.
The table walk and set construction remain outside the proof.

A reference failure or a binding gap that prevents a decision produces
an Error with exit 2 and no executed case. Project and source failures take precedence and
produce Failed with exit 1. Reports retain the selected row in both
cases when the destination is independent of the inputs. For a new
directory, the export preflight checks the paths in the registered
source map and both assembly manifests when either inventory is selected.
The project proof covers the pinned census route, classification of
failure events and preservation of the supplied diagnostic. Acquisition,
conversion of producer events and message formatting are tested in Rust.
It protects each missing file and its immediate parent, including
fallbacks that a working copy can mask. It checks paths without reading
their contents. A conflict stops the plan before any directory creation.
Verus checks the producer route and metadata decisions on supplied
facts. File access, hashing, metadata decoding and C# binding remain
outside those proofs.

The four shared checks look up a registered name before falling back to
the checkout. Open and decode only the selected file for each invocation,
even when two assertions inspect the same proof. The three graph methods
use their own embedded sources. They need neither a checkout nor Git.
The Make assertion belongs to the workflow suite.

The remote-state class contributes 13 methods. The four revision arguments
have separate test IDs. Only the inert-literals theory can request the
registered WorktreeCommandTests.cs file. Check its ID and exact input
key before execution. The other 15 cases use their own text and require
neither a repository nor a command. The selected read uses the regular
file reader and returns lookup and read failures to the timed row. Keep
reports outside the source paths. When exporting that theory, protect
a missing checkout on fallback and the selected file and its parent
against creation by the report. The proof covers the requested key
and ID, while filesystem observations, text decoding and syntax
recognition are tested separately.

The installed command supervises its Git processes during source selection,
inventory queries, copy checks and cold-build fixtures. On INT, TERM or HUP,
it stops the owned Git group, reaps the child and terminates by signal before
any success report. Inherited ignored signals stay ignored. This behavior
covers members of the owned process group. When Git alone receives a
signal the runner stops helpers in its group before reaping the leader.
The library installs no signal handlers.

Each selected query reads the live checkout afresh. Inventory exceptions
fail only the corresponding row. Preserve the original identity and record
the specific exception type with its diagnostic. An invalid Git configuration
prevents the dependent query from running. Direct file and assembly queries
can still run. The cold-build producer distinguishes invalid UTF-8 from a
valid diagnostic containing the same text. The runner forwards the complete
decoder message and adds the exception name to ordinary inventory failures.

Git launch exceptions, inventory timeouts and unhandled setup or copy
guard exceptions fail the ordinary fact or theory. Only guard exceptions
use the raw reason for the writer's SkipException prefix. Preserve the
checkout assertion's explicit text even when empty. Invalid inputs such
as a relative Git executable can yield an error without executing a test.

A missing or empty export path skips the writer. A nonempty path requests
one new invocation directory. Each timed callback runs the same producer
once. Create the directory only after validation of every observation.
An invocation that selects any checkout-dependent case protects the
checkout and scratch parent across changes of filter. The assembly
budget alone needs neither directory. Before creating a report, reject
any destination that would create one of these roots. Check the working
directory traversed by Git and the absolute file lookup path that cancels
parent components before following links. Both copy and cold-build
fixtures compare the canonical scratch parent with the physical checkout.
Protect both paths using the same canonicalization as the fixtures. It can
traverse a long string of separators even when a single metadata lookup
cannot. An empty pathname stays unresolved regardless of directory
creation. A report must also leave missing input directories before a parent
component absent. For a destination containing `..`, check each directory
that recursive creation would supply, including one left by the next
parent component. Resume physical lookup when traversal returns to an
existing directory. A later symlink may traverse a directory that the
same export would already have created under that physical parent. Link
targets cannot request additional directories. When a protected root
is missing, limit expansion through planned directories to 40 links
and reject cycles before writing. With all protected roots present,
recursive creation can leave an empty intermediate directory outside
the checkout if it encounters a link cycle. No TRX is published on
that failure. Repair the destination and retry the same invocation.
A dangling checkout link protects the missing target by its physical path.
Report creation cannot make a file traversable as a directory, shorten
the input spelling or resolve a link loop. The selected producer handles
such lookup failures. For a missing input, follow dangling links a component
at a time using directory descriptors. Compare the device and inode of
each existing parent and the remaining path components. Compare the raw
and lexical names byte for byte before reusing a lookup. The raw name
or concatenated targets can exceed the system path limit independently.
Unexpected I/O faults still fail preflight. Choose an output
outside source paths searched by Git. Prior reports under those paths
can become untracked inputs on the next invocation. Compare exported
counts with the run before retaining the report.
The caller must treat an I/O error as an infrastructure failure.

Verus checks each position and identity comparison, the distinct method
count over the supplied identities, the executed-state predicate and
the status reduction. It checks Git eligibility for a supplied request, verdicts for typed case results and
the parent comparison given device and inode values, the output decision
given four overlap flags and consistency of supplied export counts. It checks substring matching on folded bytes,
comparisons for present and missing fields, operator precedence and
pointwise composition of row sets. The catalog, lexical analysis, field
projection and folding, stack management, method dispatch, observation
sources and storage are outside these proofs.

## Source selection

Call `registered_sources(checkout, install, git)` once at the start of
an invocation. Supply the actual working directory, authenticated install
root and trusted Git executable as absolute paths. An installation path
with `..` uses the short normalized spelling when it reaches the same
device and inode. Otherwise the selector resolves the physical root for
both catalog and bodies. The checkout passed to Git keeps its spelling.
Historical replay requires the actual HEAD commit and index to reproduce
staged deletions.

Keep the returned `RegisteredSources` alive throughout execution and
borrow its slice as `native::ProjectInputs::registered`. When expansion
would exceed the pathname limit, a private alias keeps the selected
installation reachable. Linux uses an open directory under
`/proc/self/fd`. macOS uses a temporary directory link. Both require
the same directory identity as the supplied installation. These paths
are valid only in the selecting process while it owns the result.

An empty slice leaves all lookups to the checkout. The selector returns
file locations in catalog key order. The native plan borrows the selected
paths and reads source bodies when the selected assertions need them.

The three Git queries list cached paths, staged deletions and untracked
paths under `tools` in that order. Even when a staged deletion reappears
as an untracked file, the registered map omits it. Individual inventory
queries still observe the invoking checkout afresh. Selection stops at
the first failed query. Each query uses the checkout supervisor's
120-second deadline and 64 MiB diagnostic limit. The selector opens
only regular files for pins, inventories, catalogs and cached archives.
Verus covers the choice of catalog and path precedence given the input
facts. Filesystem observations, Git output, hashes and parsing are
external to these proofs.

`Meta/admission-selftest/source.json` chooses the revision and pins its
inventory. Earlier checkouts can select a revision with
`Meta/tools-release.json`. The historical comparison uses four inventories, their
architecture catalogs and content-addressed source files. A tracked file,
including a missing tracked file or staged deletion, takes precedence over
the installed copy. The runner also respects checkout overrides and the
authenticated historical installation. When neither selector exists the
runner uses the checkout directly.

The host pins the complete installation archive. The inventory digest
covers the inventory. It does not authenticate each subsequent filesystem
read. Restore the previous architecture profile as a unit to roll back.

## Installation boundary

The [installed selector](src/installed.rs) uses an adjacent
`architecture-reference` directory. Seven cases require the ordered
`framework.tsv` and `application.tsv` manifests and their respective
`framework/` and `application/` data. Their pins identify the Linux x64
replay profile on every target. The separate `budget.ecma335` input must
match the executable's own operating system and architecture. A failure
in one required input does not stop unrelated assertions. An unavailable
list fails when the case needs it, preserving earlier source failures.
Export protects missing manifests, budget data and member paths in both
groups, including during a run that selects no cases. Keep reports outside
the installation.

## Component package

The [three target builds](../.github/workflows/architecture-project.yml)
produce `architecture-project-<platform>.tar.gz`. Each contains only the
Rust executable and its license. The installed command can run a selected
case that reads the caller's live files without any reference material.
For example, in a checkout with a live solution and no inventory selector,
use the project command above with
`--filter FullyQualifiedName~CanonicalSolutionIncludesTruthOwnedTestProjectExactlyOnce`.
A selected case requiring missing reference data must fail.

[Build the component](BUILD.md) separately from the installed input profiles.
The component alone cannot run the complete project on the current host.
Qualification requires source authority for the selected revision, permission
to distribute the required facts, and a verified installation of the full
profile. Keep existing host pins until those checks and rollback succeed.

## Verification boundary

The [Verus module](src/policy.rs) checks the selector and option shape,
the prepared input digests, manifest selection, the budget digest for
each target, source precedence and the relationship between execution,
export and exit status. It assumes correct file observations, digests,
parsed data and invocation results. Process management and publication
are tested separately. The installed test uses a Rust Git double. Use
the host Make target to qualify a particular installation and checkout.
