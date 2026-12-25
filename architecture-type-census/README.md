# Production type census

This library implements the assertion and the type census over bound observations for
[ProductionTypesAreNotReferencedOnlyByTests](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionTypesReferencedOnlyByTestsTests.cs).
The shared native C# binder and project runner are separate integration requirements.
The library has no command, fallback parser, archived answer or result exporter.

## Calling contract

Filter on `METHOD` and its display name. Time one call to
`METHOD.execute(&files, resolve)` for the selected identity. Inspect its
`outcome` even when the caller does not export XML. Preserve the assembly,
class, method, display name and full test ID from the observation.

1. Supply the complete ordered [effective file enumeration](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/CanonicalSources/RepositoryEnumeration/GitIndexRepositoryFiles.cs).
   The caller owns authentication, logical slash paths, absolute physical
   files, [staged deletions and precedence](../architecture-project/src/sources.rs).
   At the installed checkout append only the missing registered keys after
   the live files. Propagate selection errors before calling. The library
   reads each case-sensitive `.cs` path once per call, including Blueprint.
   A duplicate key or read failure stops before binding.
2. The resolver receives all selected paths and decoded texts in order and
   the contents of `ImplicitUsings.g.cs`. Bind a single preview-language DLL
   compilation named `ProductionTestOnlyTypeAnalysis` with unsafe enabled
   and the distinct trusted platform references. Traverse only the selected
   trees. Preserve default original-definition symbol equality across files.
   Return one ordered `BoundFile` per logical path. Include base type and
   delegate declarations, extension groupings, CSharpErrorMessageFormat
   names, simple names, and every Main method on the merged symbol, including
   other partial declarations outside the candidate roots. Use the return
   type's simple name, its Int32 special type, void flag and the exact
   parameter facts. String arrays are tested by element special type.
3. For each SimpleName bind a named type, an alias targeting a named type
   or another result. For invocation expressions preserve ReducedFrom,
   IsExtensionMethod, both containing types for extension groupings and
   the lexical type chain at the call. Unbound symbols in the original
   semantic model have no edge. Return an error for unsupported binding or
   incomplete traversal. File coverage is checked, but a provider that
   silently drops symbols within a file violates the trusted contract.
4. The [census](src/census.rs) combines partial declarations only under
   `tools/StrataLint.Cli/`, `tools/StrataLint.Engine/` and
   `tools/StrataLint.Scribe/`. It collects witnesses from all selected files.
   An ordinary extension credits its original owner. A C# 14 extension
   grouping credits the outer class only from outside its lexical chain.
   Non-entry types with no references or only `tools/tests/` references
   remain in the census. Only `StrataLint.Scribe.QuestPdfWriter` is allowed.
   A failed assertion includes every census entry and its distinct ordinal
   paths. Binding errors have a separate outcome from assertion failures.

## Verification boundary

[Strict Verus](src/policy.rs) checks byte comparisons, source and root
selection, declaration eligibility, alias and extension targets, lexical
containment, the Main signature test, vacuous and nonempty reference
classification, exact allowance and the final universal decision. Enumeration,
file decoding, semantic facts, symbol interning, joins, witness sets, ordering
and rendering remain trusted. The [tests](tests/production.rs) use typed
symbol fixtures and real temporary file I/O. They do not establish parser
equivalence. Qualification on the full selected compilation requires the
native resolver and an actual runner call.

Run the registered build and tests with the pinned toolchain in this directory.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -j2 -- -D warnings
cargo test --locked -j2
cargo build --release --locked -j2
```

The [workflow](../.github/workflows/architecture-type-census.yml) verifies
the same decision module with the repository's pinned Verus.
