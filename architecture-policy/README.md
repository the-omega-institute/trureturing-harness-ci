# Architecture file policy

The Rust library `architecture_policy` evaluates thirteen file-based methods of
`StrataLint.ArchitectureTests`. It has no command, process launcher, source
archive, managed dependency, result writer or host configuration.

## Calling contract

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

Iterate `METHODS` and call `method.execute(inputs)` inside each timed execution.
`evaluate(inputs)` executes the same array in order when individual timing
is unnecessary. Each observation carries the assembly, fully qualified
class, method, display name, test ID and first outcome. An error in one
method leaves the next one runnable. `Assertion` carries the assertion
diagnostic, `InvalidOperation` reports a read failure and `UnsupportedSyntax`
reports a decoding or XML error. Infrastructure diagnostics are native.
`ArgumentOutOfRange` is reserved for compatibility with the other policy
library. The caller owns timing, evidence, filtering and aggregate status.

## Scope and trust

The ordered methods implement hang-guard routing, the two budget scans,
the two D5 enumeration checks, the four workflow checks, solution membership
and the three direct test project reference checks. Hang routing is a text
scan with a triple-quote parity rule. Workflow detection uses the original
same-line, same-semicolon-segment predicate. Neither is a language parser.

Verus checks the production functions in `src/policy.rs`. They cover scan
eligibility, non-overlapping byte counts, argument boundaries, occurrence
parity, membership and cardinality decisions, first failed predicates,
the first difference of ordered byte lists, XML declaration compatibility,
the declaration code-unit check, stream restart byte count, residual BOM
check, initial declaration probe, name-unit membership in supplied ranges,
namespace declaration uniqueness given prior membership, implicit element
prefixes, reserved declaration prefixes,
qualified attribute classification, prefix binding and normalized `xml:space` checks, and processing instruction
decisions given the target, raw suffix, offset and declaration status.
Character range data and extraction are trusted. The proof also trusts
enumeration, path and token recognition, the file system, encoding
detection, decoding, declaration parsing, label normalization, XML parsing,
ordinal ordering and message rendering.

Plain text uses UTF-8 or BOM-marked UTF-16/32. Project XML can also signal
byte order in its opening markup. Before comparing references the reader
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
`Dependencies/TestProjectTopologyPolicyTests.cs` and `Dependencies/DependencyDirectionTests.cs`.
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
