# Executable entries in production projects

For native ArchitectureTests, call `METHODS[0].execute(files)` inside
one timing interval for
[TrackedDotnetExecutableEntryPointsAreEnumerated](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/RetiredLedgerSurfaceTests.cs#L15-L26).
The result carries the original assembly, class, method, display name, full
test ID and outcome. A failed call retains its category and first diagnostic.
The library writes no reports, spawns no processes and keeps no results
between calls.

## Inputs and decisions

The caller supplies the complete ordered repository enumeration. Each
`architecture_policy::File` pairs its slash-separated repository path with
the authenticated physical input. Source precedence and path safety belong
to the caller. A missing enumeration is an acquisition error. An empty
enumeration reaches the ordered assertion with an empty actual sequence.

```text
ordered files -> project XML -> sorted projects -> selected source text
              -> method and global statement sites -> owning executables
              -> distinct ordinal descriptions -> one observed result
```

The [original graph](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraph.cs#L203-L304)
defines a small subset of project evaluation. Load every case-sensitive
`tools/**/*.csproj` outside `tools/tests/` in input order, including libraries.
Use the checked XML and text readers of [architecture-policy](../architecture-policy).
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

Pass the whole selection to [architecture-source-graph](../architecture-source-graph).
Its closed subset supports ordinary static methods and has no global
statements. Use each returned method's name, display and declaring path.
When that graph reports unsupported syntax, discard the incomplete graph
and inspect the entire selection for explicit declarations and globals.
Only a complete pass supplies descriptions. The graph's current subset
excludes the original array signatures, so those source catalogs require
this declaration pass.

The C# grammar supplies declaration sites and global statements. The
visitor reads explicit namespace and containing type names, modifiers,
identifier values, built-in parameter types and array ranks. It ignores
local functions, comments, strings, calls and explicit interface methods.
Each eligible declaration belongs to its own source path. A library-only
source contributes no entry. Every selected tree must parse.

The visitor has no symbol resolver. Conditional declarations, generic
entry owners and methods, parameter modifiers and named parameter types
including `System.String[]` and aliases can require semantic facts. They
produce `UnsupportedSyntax` with the source and byte offset. Full support
requires the shared source graph to expose active, normalized ordinary
methods with declaring path, static flag, identifier and C# diagnostic
display, plus global statement paths. This library does not establish
equivalence for rejected syntax, compiler recovery or shadowing.

`InvalidOperation` covers unreadable files, escaping includes and missing
entries. The include diagnostic retains the rejected pattern. XML errors
use the shared reader's category and detail. The caller must preserve
the full failure even when recording a single failed outcome in the
project execution plan.

## Verification and recovery

Run `cargo fmt --check`, `cargo clippy --locked --all-targets --all-features
-- -D warnings`, `cargo test --locked -j2` and `cargo build --release
--locked -j2` here. Run the pinned Verus executable with
`--crate-type=lib --no-cheating --no-external-by-default src/policy.rs`
and a private output path. The verified functions decide path scope,
default and explicit inclusion, segment normalization, glob tokenization
and matching, executable flags, the method predicate and the first
executable with neither kind of entry. The shared ordered assertion uses
the verified first difference in architecture-policy.

Trust boundaries include the input catalog, decoding and XML parser,
UTF-16 conversion, syntax trees, declaration extraction, source ownership
collection, counting, display construction, sorting and deduplication.
Restore the affected input and call the method again to recover. The
library has no installation hook, persistent index or independent package.
