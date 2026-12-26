# Architecture file policy

The Rust library `architecture_policy` evaluates thirteen file checks, three
registration checks and five production assembly checks from
`StrataLint.ArchitectureTests`. It has no command, process launcher, source
archive, managed runtime, result writer or host configuration. The five
assembly checks require managed assembly files as input data.

## Dispatch one selected case

Call [dispatch::execute](src/dispatch.rs) with the selected canonical test
ID, checkout, assembly directory, registered source paths and an enumeration
callback. Place the call inside that case's timing interval. The callback
returns ordered logical names and physical paths. Request a fresh list on
every call, even when the scope repeats.

| Request | Required enumeration |
| --- | --- |
| `Current` | Architecture test projection including selected registered sources |
| `DeclaredTests` | Architecture test projection under `tools/tests/` |
| `DeclaredD5` | Architecture test projection under `D5/` |
| `Tracked` | Engine tracked paths and applicable release files before registration adds absent paths |

The D5 check reads the current projection before the declared D5 list.
The workflow exemption compares tracked names from one test enumeration
against content from a second. The Compile input check uses the current
projection. The two other registration checks use the engine enumeration.
Direct solution, project and assembly checks do not request enumeration.
Resolve registered paths first, even if a selected file is missing.

`Ok(None)` means the ID is outside these tables. A duplicate ID or a failed
enumeration cannot supply an observation. A selected test may itself
report a read failure. Validate each returned observation
against the full selected identity and record its outcome before continuing.
The caller owns fail-closed handling of unresolved selections, authentication,
Git reads, timers and any requested report. Verus checks exact byte matching
at each table position and unique selection. Table construction, binding
each callback to its scope, I/O and the sequence of calls are tested.

A caller with a fallible path resolver can instead select a
[`Producer`](src/dispatch.rs) by full ID and call `invoke`. Supply a fresh
enumeration callback and a registered-first direct lookup. Both propagate
their first error. The producer identity remains available on failure.
For the paired TestEvidence check, compare the assembly references before
requesting the project path. Verus checks this decision given the comparison
and the presence of a paired project. The caller authenticates DLLs.
Assembly parsing, file reads and callback ordering are tested separately.

## Immutable input snapshots

Resolve and authenticate the selected files before invoking the library.
Pass absolute physical paths and slash-separated repository names. Preserve
the order, multiplicity and scope of each independent enumeration. In
particular, deriving `d5` by filtering `files` defeats the completeness check.
Do not convert enumeration or selection errors into empty lists.

| Inputs field | Provider |
| --- | --- |
| `files` | Complete candidate enumeration |
| `tests` | Declared `tools/tests` enumeration |
| `d5` | Declared `D5` enumeration |
| `solution` | Selected `tools/StrataLint.sln` |
| `functional`, `architecture`, `scribe` | Selected `tools/tests/<name>/<name>.csproj` for `StrataLint.Tests`, `StrataLint.ArchitectureTests`, `StrataLint.Scribe.Tests` respectively |

For a fixed snapshot, iterate `METHODS` and call `method.execute(inputs)`.
This convenience API uses the same test list for both exemption reads.
`evaluate(inputs)` executes the same array in order when individual timing
is unnecessary. Each observation carries the assembly, fully qualified
class, method, display name, test ID and first outcome. An error in one
method leaves the next one runnable. `Assertion` carries the assertion
diagnostic, `InvalidOperation` reports a read failure and `UnsupportedSyntax`
reports a decoding or XML error. Infrastructure diagnostics are native.
`ArgumentOutOfRange` is reserved for compatibility with the other policy
library. The caller owns timing, evidence, filtering and aggregate status.

## Production assembly references

For the five production methods of `DependencyDirectionTests`, iterate
`dependencies::METHODS` and time each `method.execute(inputs)` separately.
`dependencies::evaluate(inputs)` returns the same five observations in
declaration order. Supply two absolute paths in `dependencies::Inputs`.

* `assemblies` selects the matching build's assembly directory
  (`project-tests/assemblies` in the Admission distribution). Each call
  opens only its own DLL. The CLI uses `StrataLint.dll`. The other files
  are `StrataLint.Engine.dll`, `StrataLint.TestEvidence.dll`,
  `StrataLint.Configuration.dll` and `StrataLint.Scribe.dll`.
* `test_evidence_project` selects
  `tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj` with the
  caller's existing issued-file precedence. Only TestEvidence opens this
  project, after its assembly matches. It uses the same project reader
  and ordered assertion as the test project checks.

The reader uses [cildec 0.1.0](https://crates.io/crates/cildec/0.1.0)
under the MIT license to inspect PE/CLI metadata without loading code.
It checks the declared metadata extent, table stream and assembly name.
It reads direct `AssemblyRef` simple names, keeps duplicates, removes the
platform names and sorts in ordinal UTF-16 order. Project and package
dependencies cannot substitute for emitted references. Missing files
produce `InvalidOperation`. Metadata read errors and unexpected assembly
names produce `UnsupportedSyntax`. List differences produce `Assertion`.
Native input errors do not reproduce CLR loader exceptions.

Verus verifies the production platform filter over the full sequence and
the first difference of the ordered lists. Input authentication, the DLL
to project mapping, the expected lists, file reads, PE and XML parsing,
sorting, method orchestration and diagnostic formatting remain trusted.
The reader does not validate unrelated code, resolve transitive
dependencies or establish that the DLL came from the selected build.
The caller owns provenance and scheduling. Withdrawing the module, its
dependency and its file registrations leaves both other entry points
unchanged.

## Registration and topology

Use `registration::METHODS` for three more individually timed calls. Each
`method.execute(registration::Inputs { checkout, files, registered_sources })`
returns the same `Observation` type as the file checks. Alternatively,
`registration::evaluate` returns the three observations in order. Each
call reads current inputs independently. Validate selection, identity
coverage and outcomes directly in the caller. No report is needed.

Supply the checkout root, the complete ordered candidate enumeration
(`files`) and the separate ordered authenticated dictionary
(`registered_sources`). Each entry in either slice is a `File`. Keep the
original key, selected physical path and precedence. For the installed
checkout, the complete enumeration already includes absent issued keys
after local entries. Do not infer the dictionary from that enumeration.

* The Compile check reads the manifest from the checkout when enumerated.
  First check all registered patterns, then read each project in ordinal
  path order, preferring the issued file over the checkout path. Only an
  unqualified `Compile` with an unqualified `Include` participates.
* Both topology checks append absent dictionary entries to the enumeration
  and read the manifest and all case-sensitive `.cs` and `.csproj` entries
  before binding. The script role precedes the sorted proof project list.
  The debt calculation consumes declared references, including edges from
  cross-cutting tests to other tests. The closed set of six debt kinds is
  exhaustive. At least one local owned pair must avoid every debt endpoint.
  External tests can fulfill product ownership but cannot witness that pair.

The registration reader validates current and historical declarations, then
binds current projects and visits declared references. It checks exact Compile
members even if excluded. The original caller discards the expanded wildcard
set, so only pattern validation and exact-input presence affect these facts.
Invalid registration and XML return `UnsupportedSyntax`. Unreadable selected
files return `InvalidOperation`. Parser diagnostics are native.

Compile checks use the same document reader as the reference checks.
An unqualified Compile element includes one in a reset default namespace.
A qualified attribute such as `q:xmlns` leaves that namespace unchanged.
The implicitly qualified `xml:Compile` and `xmlns:Compile` are excluded.
Include must be an unqualified attribute. Each document loads completely
before inspecting its elements. Projects remain in original path order.
The Compile failure renderer uses the source order of declarations and
the [detached element namespace rules](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml.Linq/src/System/Xml/Linq/XLinq.cs#L306-L347).
It recovers adjacent CDATA and text boundaries from the source while
taking decoded values from the parsed document. A descendant in the
`xmlns` namespace loads successfully but prevents serialization of that
Compile item. The [xUnit formatter](https://github.com/xunit/assert.xunit/blob/3603bc6083cfd3cba20071b840bf04c4380eec33/Sdk/ArgumentFormatter.cs#L255-L275)
reports a reflection failure in place of the whole item. This keeps the
assertion failure and withholds the unprintable subtree's contents.

Verus covers the prefix and substring tests, empty namespace decision,
eligible Compile name, proof ordering, cardinality,
ownership and edge debt decisions, normalized debt incidence and existence
of an unaffected pair. Identity keys use one scalar per input scalar. The
verified casing decision takes the Rust uppercase fallback and implements
the simple Greek capitals and exceptions observed with .NET 10.0.3
[OrdinalCasing](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.CoreLib/src/System/Globalization/OrdinalCasing.Icu.cs#L156-L185).
Unicode tables, JSON object parsing, schema validation, reference traversal,
group construction, input selection, XML parsing and diagnostic rendering
remain trusted. Equivalence across every runtime or Unicode version and
arbitrary XML subtree serialization has not been established.

## Scope and trust

The ordered methods implement hang-guard routing, the two budget scans,
the two D5 enumeration checks, the four workflow checks, solution membership
and the three direct test project reference checks. Hang routing is a text
scan with a triple-quote parity rule. Workflow detection uses the original
same-line, same-semicolon-segment predicate. Neither is a language parser.

Verus checks the production functions in `src/policy.rs`. They cover scan
eligibility, non-overlapping byte counts, argument boundaries, occurrence
parity, membership and cardinality decisions, first failed predicates,
the first difference of ordered byte lists, byte order and BOM length
selection for text and XML, XML declaration compatibility,
the declaration code-unit check, stream restart byte count, residual BOM
check, initial declaration probe, name-unit membership in supplied ranges,
namespace declaration uniqueness given prior membership, implicit element
prefixes, reserved declaration prefixes,
qualified attribute classification, prefix binding and normalized `xml:space` checks, and processing instruction
decisions given the target, raw suffix, offset and declaration status.
Character range data and extraction are trusted. The proof also trusts
enumeration, path and token recognition, the file system, byte slicing,
decoding, declaration parsing, label normalization, XML parsing,
ordinal ordering and message rendering.

Plain text defaults to UTF-8. A BOM selects UTF-8, UTF-16 or UTF-32
for either reader. Only XML infers byte order from an unmarked opening
`<` at offset zero. Check UTF-32 before the overlapping UTF-16 prefix
and keep the opening character. XML decoding rejects malformed units,
including a trailing single byte in UTF-16. Before comparing references the reader
checks the declaration against the observed bytes and applies the
[.NET 10 version prefix and standalone rules](https://github.com/dotnet/runtime/blob/v10.0.3/src/libraries/System.Private.Xml/src/System/Xml/Core/XmlTextReaderImpl.cs#L3784-L3828).
Declaration fields accept only the reader's
[attribute value code units](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml/src/System/Xml/XmlCharType.cs#L94-L96)
before the version prefix `1.0` is checked. Without an encoding marker
the [temporary decoder](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml/src/System/Xml/Core/XmlTextReaderImpl.cs#L3165-L3178)
promotes bytes through the declaration and
[resumes](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml/src/System/Xml/Core/XmlTextReaderImpl.cs#L3312-L3319)
at their re-encoded length. A second leading BOM is invalid. The
case-insensitive target `xml` is reserved for the lowercase declaration at
offset zero. Every processing instruction requires an unqualified target
followed by XML whitespace or an immediate `?>`. Longer names such as
`xml-stylesheet` are allowed. Comments and CDATA are not instructions.
The [initial declaration check](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml/src/System/Xml/Core/XmlTextReaderImpl.cs#L3584-L3604)
examines the byte following `<?xml` before an unmarked UTF-8 stream is
decoded. A BOM bypasses this byte probe. The decoded PI targets and
qualified names use the XML 1.0 fourth edition NCName sets from
[XmlCharType](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml/src/System/Xml/XmlCharType.cs#L36-L75)
under the MIT terms in NOTICE. The document reader checks every project
before inspecting its members. Only the default namespace can be reset
to an empty URI. After removing XML whitespace, `xml:space` must be
`default` or `preserve`.

The reader supports Unicode
project files and ASCII-only inputs with an ASCII label. Unknown encodings
fail as `UnsupportedSyntax`. The document parser is `roxmltree` without DTD
expansion. The library does not verify the compiler, Git index or other
architecture methods.

Namespace declarations are unique within each start tag, including the
default namespace and the reserved `xml` binding. The prefix `xmlns` cannot
be declared. An ordinary qualified attribute such as `q:xmlns` requires a
bound prefix and leaves the default namespace unchanged. The [XDocument namespace manager](https://github.com/dotnet/runtime/blob/dc5fd7a8dce8309e4add8fd4bd5d8718f221b15a/src/libraries/System.Private.Xml/src/System/Xml/XmlNamespacemanager.cs#L56-L71)
predefines both `xml` and `xmlns`. Elements with either prefix retain their
local name and namespace URI. In particular, `xmlns:ProjectReference` is
selected by local name. The attribute `xmlns:xmlns` remains invalid.

The [tree parser](https://github.com/RazrFalcon/roxmltree/blob/b04f75f6a0d17c6248de3eb1b1013bf1bbac44ae/src/parse.rs#L779-L836)
classifies attributes by local name and only supplies the implicit `xml`
binding for attributes. The reader uses
[xmlparser 0.13.6](https://github.com/RazrFalcon/xmlparser/tree/28ce4a6b52c6b4abba07dd7d6c7f8cc39cc842aa)
under Apache-2.0 or MIT to locate names in markup for reversible escaping.
The input file, values, comments and CDATA remain untouched. Tokenization,
name escaping and restoration, scope lookup and duplicate tracking are
outside the Verus proof. Parser diagnostics may use transformed positions.

## Source and license

The assertion contracts and original messages come from
[Tools at 372fa6de](https://github.com/the-omega-institute/trureturing-tools/tree/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests)
under [Apache-2.0](LICENSE). See [NOTICE](NOTICE). The corresponding files
are `Determinism/HangGuardRouting{,Tests}.cs`, `Runtime/BoundedProcessRunnerBudgetTests.cs`,
`Runtime/ColdBuildBudgetReviewLineTests.cs`, `RepositoryIo/WorkflowTestProhibitionTests.cs`,
`Dependencies/TestProjectTopologyPolicyTests.cs`, `Dependencies/DependencyDirectionTests.cs`
and [Dependencies/AssemblyReferencePolicy.cs](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/Dependencies/AssemblyReferencePolicy.cs).
The registration checks also follow `RepositoryIo/EngineeringProjectRegistrationTests.cs`,
`RepositoryLayout.cs`, and the fixed
[engineering schema](https://github.com/the-omega-institute/trureturing-tools/tree/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/StrataLint.Engineering)
and [registry and topology policies](https://github.com/the-omega-institute/trureturing-tools/tree/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/StrataLint.Engine/RepositoryIo).
Test identities are from the
[fixed Admission distribution](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459).
No old results are used at runtime.

## Verification

The [registered projects](../.chrono-harness/projects.json) build the
library and run its dedicated Rust tests with the locked dependencies.
The [file policy workflow](../.github/workflows/architecture-policy.yml)
checks formatting, tests and the release build on Linux x64, Linux arm64
and macOS arm64. It verifies the production decision module with the
repository's pinned Verus on Linux x64 and macOS arm64.
