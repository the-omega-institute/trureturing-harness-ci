# Architecture source graph

The Rust library executes the three
[ProductionSourceGraphTests](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraphTests.cs#L5-L72)
independently. Each method compiles its own two original text inputs into an
in-memory index. The four files under `fixtures/` contain the concatenated
string literals, including final LF. They are data. No input archive, XML
report, external command, checkout, managed runtime or prior result is needed.

## Runner contract

Iterate `METHODS` in declaration order, select by `test_id()` against the
runner's independent plan, and time each selected `execute()` separately.
A call returns its original assembly, fully qualified class, method, display
name and UUID together with `Passed` or `Failed { kind, message }`. Preserve
the complete first error. Continue independent cases. Selection, timing,
identity checks, export and exit belong to the project runner in #1030.
Only `execute()` produces an observation. Use `check(sources)` to exercise
the same assertion with changed inputs while keeping its expected path fixed.

| Consumer under `tools/Synthetic/` | Assertion after selecting the sole Target |
| --- | --- |
| MethodGroupConsumer.cs | The explicit SomeDelegate cast binds the method and includes this path. |
| LexicalOnlyConsumer.cs | The comment and literal contribute no bound site. Exclude this path. |
| InvocationConsumer.cs | The static call with argument 1 binds the method and includes this path. |

## Shared interface and limits

```text
Source { relative_path, text }[] -> Graph::from_sources -> methods()
                                                        -> references()
single_method(name) -> declaration index -> production_reference_paths(name)
                                        -> consumer path membership
```

Pass the entire ordered selection with decoded text and slash-separated
repository paths. Keep selection errors outside the graph. A method exposes
its path, namespace-qualified owner, name, parameter, result and access.
Each reference carries its source path, UTF-8 byte offset, invocation or
method-group kind, and borrows of the caller and exact declaration. Identities are
local to this selection. A matching simple name alone cannot bind a use.

The implementation follows the original
[declaration and reference queries](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraph.cs#L158-L201)
for ordinary static methods. After parsing, zero or multiple non-`.scribe.cs`
definitions fail `Assert.Single` before reference lookup. The suffix comparison
is ordinal. All selected files contribute uses. Reference paths are distinct
and sorted by UTF-16 ordinal order. Membership failures retain the xUnit
assertion, collection and path. The failure formatter follows
[xUnit 2.9.3](https://github.com/xunit/assert.xunit/tree/3603bc6083cfd3cba20071b840bf04c4380eec33/Sdk)
and the sibling architecture policy's collection diagnostics.

This binder handles simple namespaces, static classes, named delegates,
ASCII identifier values including verbatim and Unicode escape spellings,
zero or one `int` or `bool` parameter, literal string constants, and single
return expressions. It resolves exact calls within the class or through a
same-namespace type, and explicit delegate casts. It rejects unsupported
syntax and uncertain bindings with `UnsupportedSyntax` and source context.
The original model can use Roslyn candidate symbols on invalid calls. Here
ambiguous, inaccessible, shadowed or inexact references fail the query.
There is no general C# compiler or diagnostic equivalence guarantee.

* #1027 owns project inclusion, executable selection and entry point policy.
  Use the method declarations on supported sources. Full selection still
  needs broader signatures, namespaces, method bodies and global statements.
* #1028 owns the separate all-source universe including Blueprint. Map each
  selected path and text to a borrowed Source. A bound `receiver_type` can
  witness a type use. An unqualified call supplies no receiver type, even
  when the method has an owner. Intern declarations within the same graph
  before assigning type IDs. Full type discovery, partial declarations,
  aliases, extensions and other type uses remain open. Until complete,
  return an error from the census resolver. Never supply partial BoundFile
  records or treat a rejected selection as a zero-reference finding.

## Verification and delivery

The [workflow](../.github/workflows/architecture-source-graph.yml) runs
formatting, Clippy, locked tests and a release build on Linux x64, Linux
arm64 and macOS arm64. It runs strict Verus on Linux x64 and macOS arm64.
The registered test unit is `architecture-source-graph-tests`.

`src/policy.rs` is the production code for definition selection and suffix
exclusion, exact receiver/name/parameter matching, uniqueness, result and
access compatibility, projection of bound declaration indices to paths,
and required or forbidden membership. Verus checks these decisions on
supplied facts. Parsing, escape decoding, scope and delegate lookup, fact
construction, sorting, deduplication, diagnostic rendering and runner
integration remain outside the proof. The small graph scans declarations
per reference. Full-source performance remains unverified.

The [#459 evidence](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459)
is a fixed comparison only. The canonical 53-row TRX SHA-256 is
`c18262b0844a9d6954a6ec61539521900f436d540a43ff1b0d84172bc8af4cfe`.
It records three successes and supplies no failure or memory baseline.
This library has no release or host selection. Before runner adoption,
reverting this component and its registrations restores the previous
build surface. Preserve unrelated registry entries.
