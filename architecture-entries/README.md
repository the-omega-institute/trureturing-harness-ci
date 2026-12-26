# Executable entries in production projects

For native ArchitectureTests, call `METHODS[0].execute(files, references)` inside
one timing interval for
[TrackedDotnetExecutableEntryPointsAreEnumerated](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/RetiredLedgerSurfaceTests.cs#L15-L26).
The result carries the original assembly, class, method, display name, full
test ID and outcome. Preserve the full message and the typed outcome.
The library writes no reports, spawns no processes and keeps no results
between calls.

## Inputs and decisions

The caller supplies the complete ordered repository enumeration. Each
`architecture_policy::File` pairs its slash-separated repository path with
the authenticated physical input. Source precedence and path safety belong
to the caller. A missing enumeration is an acquisition error. An empty
enumeration reaches the ordered assertion with an empty actual sequence.

Use `Method::execute_with` when the caller must acquire the compilation
references from authenticated files. It invokes the supplier once after
all selected project and source reads succeed. A supplier error keeps
the original diagnostic and returns Error before binding. Callers with
an existing reference slice can use `Method::execute` directly.

```text
ordered files -> project XML -> sorted projects -> selected source text
              -> method and global statement sites -> owning executables
              -> distinct ordinal descriptions -> one observed result
```

The [original graph](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraph.cs#L203-L304)
defines a small subset of project evaluation. Load every case-sensitive
`tools/**/*.csproj` outside `tools/tests/` in input order, including libraries.
Use the checked XML and text readers of [architecture-policy](../architecture-policy).
For property values, discard XML whitespace-only text runs between markup
unless the nearest inherited `xml:space` setting is `preserve`. Keep CDATA
and mixed content, then concatenate descendant text in document order.
Any trimmed `Exe` or `WinExe` output marks an executable. Any trimmed
case-insensitive `false` disables default descendants. Explicit unqualified
`Compile Include` attributes add paths independently. Conditions, Remove
and Exclude do not subtract paths. Normalize relative segments before
matching, rejecting an escape above the repository root. The UTF-16
matcher advances one row per token in linear space without backtracking.

Read every selected `.cs` file. Keep a `.scribe.cs` file for analysis only
when it contains `HistoricalActiveFreezeMatches`. One file may belong to
several executables. The [entry test](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraph.cs#L114-L151)
uses ordinary static methods named `Main` and global statements. It does
not require a specific return type or select a winner among overloads.
An executable without entries fails in ordinal project order. The final
description sequence uses ordinal UTF-16 order and exact deduplication.
A mismatch uses the shared ordered collection diagnostic.

## Declaration boundary

The caller supplies trusted, distinct, fully qualified metadata type names
with CLR generic arity as `references: &[&str]`. The caller must resolve
and authenticate the [platform references](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraph.cs#L305-L325)
before execution. A missing catalog is an acquisition error. A subset
can change lookup or hide ambiguity. The test fixture contains only the
names required for its examples.

After all required reads, an empty executable set yields an empty
description sequence. If the first executable owns no selected source,
it necessarily lacks an entry. In both cases the result is independent
of binding. Otherwise pass all selected sources together with the eight
implicit imports to [binding::entry_sites](../architecture-source-graph/src/binding.rs).
Use each returned method's effective static flag, canonical display and
source path. Include static extension members and keep global statements
by path. All declarations and global imports participate. Bind local
imports in relevant scopes and follow signature dependencies. An unused
local import in an unrelated file cannot decide the assertion.
Resolution of qualified and aliased types, identifier escapes,
shadowing and literal guards around modifiers belongs to that binder.

Return one `architecture_entries::Observation`. Match its `Outcome` directly.

| Outcome | Meaning | Single-case plan |
| --- | --- | --- |
| `Passed` | The actual ordered descriptions matched. | Executed, exit 0 |
| `Failed { kind, message }` | File, project XML, include, missing entry or assertion failure. Preserve the shared category and detail. | Executed, exit 1 |
| `Error { message }` | Binding could not complete. Preserve every ordered diagnostic, including paths and byte offsets. | Unexecuted, exit 2 |

Binding errors discard the entire index. There is no alternate syntax
walk. The binder has a limited [declaration domain](../architecture-source-graph/README.md).
The binder can recover matching ordinary class declarations even when
they omit `partial`. Keep their entry sites until each method has been
assigned to its executable owners. Equal descriptions within a project
collapse to one entry. A different signature or project remains distinct.
Incompatible declaration kinds, unsupported guards, generic Main methods
and unsupported parameter modifiers can prevent evaluation. Full compiler
recovery and binding of arbitrary C# programs remain outside this contract.

## Verification and recovery

Run `cargo fmt --check`, `cargo clippy --locked --all-targets --all-features
-- -D warnings`, `cargo test --locked -j2` and `cargo build --release
--locked -j2` here. Run the pinned Verus executable with
`--crate-type=lib --no-cheating --no-external-by-default src/policy.rs`
and a private output path. The verified functions decide path scope,
default and explicit inclusion, segment normalization, glob tokenization
and matching, whitespace retention on individual text runs, executable
flags, the method predicate, first-project source ownership and the first
executable with neither kind of entry. The shared ordered assertion uses
the verified first difference in architecture-policy.

Trust boundaries include the input catalog, decoding and XML parser,
run boundaries, UTF-16 conversion, metadata, binding, source ownership
collection, counting, display construction, sorting and deduplication.
Restore the affected input and call the method again to recover. The
library has no installation hook, persistent index or independent package.
