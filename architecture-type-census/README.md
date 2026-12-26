# Production type census

This library implements the assertion and the type census over bound observations for
[ProductionTypesAreNotReferencedOnlyByTests](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionTypesReferencedOnlyByTestsTests.cs).
The library uses the [shared declaration index](../architecture-source-graph/src/binding.rs).
The [project runner](../architecture-project/src/native.rs) requires the
assertion outcome. Other callers can request the complete list of findings.
The library has no command, fallback parser, archived answer or result exporter.

## Assertion outcome

The project calls `METHOD.decide_graph_with(&files, acquire)`. A source
read failure stops before reference acquisition. A failure in acquisition,
declaration indexing, syntax, conditional scope, import alignment or source
identity stops the decision even when other references are sufficient.

Each distinct production type needs a confirmed reference outside
`tools/tests/`, a qualifying runtime entry or the exact allowance below.
An unresolved name or invocation supplies no evidence. Once every candidate
is covered, learning about additional uses cannot invalidate a confirmed
use, change a declaration or remove an exemption. The caller receives
`Passed` without a provisional census. Otherwise a remaining site error
prevents an assertion failure and the runner reports an error. With full
binding the assertion lists all findings, including allowed entries.

When the ordinary query cannot resolve a production use, the assertion
may still establish a source type at an identifier or an extension owner
at an invocation. Both queries use the current source node and graph.
Interface identities and framework method signatures come from the same
authenticated assembly selection. A missing fact leaves the site unresolved.
The owner of a grouped extension needs a call from outside the owner's
lexical type chain. A matching method name alone supplies no evidence.

## Complete census

`METHOD.execute_graph(&files, &references)` runs the same assertion with
the [census query](../architecture-source-graph/src/binding.rs) as the
only provider. Supply both projections of one authenticated reference
selection through `CensusReferences`. The caller owns the complete
assembly selection. The public type list cannot establish the absence of
an inaccessible type, a namespace or an export. Do not supplement missing
references with assemblies from a different project.

Use `METHOD.execute_graph_with(&files, acquire)` to
acquire one reference selection after every selected source has been
read. The closure runs exactly once if the reads succeed. A read failure
reports a failed method without calling it. An acquisition error stops
before binding. Both entry points use the same graph and traversal.

The traversal merges bound imports and confirmed missing roots in file
and byte order. A `MissingRoot` answer covers one identifier of one
ordinary file-level import. Its path, directive, byte range and position
in the graph's output must agree with the current parser node. Each
subsequent use requires its own answer, even in the same file. The
terminal of a bound static or alias import uses its actual target.
Metadata and namespace targets contribute no source edge. Qualifiers
and generic arguments still have independent queries.

The graph resolves ordinary names and invocations separately. A source
type or alias contributes its original definition. A supported ordinary
static method or exact overload collision contributes no extension
edge. Its receiver is still visited. Unsupported contexts include
general instance dispatch, extension lookup and some generic arguments
inside imports. A site error preserves the first diagnostic, traversal
continues and the result has no findings. A failure to construct the
graph stops before traversal.

## Provider entry points

Filter on `METHOD` and its display name. Time one call to
`METHOD.execute_bound(&files, references, &mut bindings)` for the selected identity. Inspect its
`outcome` even when the caller does not export XML. Preserve the assembly,
class, method, display name and full test ID from the observation.

1. Supply the complete ordered [effective file enumeration](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/CanonicalSources/RepositoryEnumeration/GitIndexRepositoryFiles.cs).
   The caller owns authentication, logical slash paths, absolute physical
   files, [staged deletions and precedence](../architecture-project/src/sources.rs).
   At the installed checkout append only the missing registered keys after
   the live files. Propagate selection errors before calling. The library
   reads each case-sensitive `.cs` path once per call, including Blueprint.
   The checkout reader resolves parent components before following directory
   links and checks the file type both before and after a nonblocking open.
   A duplicate key or read failure stops before binding.
2. Pass the distinct metadata names required by the [strict declaration
   query](../architecture-source-graph/README.md#strict-declaration-consumers).
   The inputs describe one preview-language DLL compilation named
   `ProductionTestOnlyTypeAnalysis` with unsafe code allowed. The synthetic
   global imports participate only in binding. Each actual declaration part
   uses its original source identity, display and every Main on that type,
   including parts outside the candidate roots. Extension groupings have
   separate IDs and never enter the candidate set.
3. Implement [Bindings](src/traversal.rs) for the current compilation. The
   consumer walks each selected syntax tree in preorder. Each visit includes
   the logical path, decoded source, syntax node, declaration index and
   innermost-first lexical type chain. Byte offsets refer to the decoded
   UTF-8 source. Calls in nested types and extension blocks retain their
   enclosing source class.

   To reuse the strict graph's source imports, call
   `METHOD.execute_with_imports(&files, references, &mut bindings)` with
   the same inputs. This variant joins each actual using directive to the
   next bound import by logical path and starting byte. For a static
   import or an alias with a source type target it takes the target's
   original definition ID at the terminal simple name on the right.
   A generic target contributes its definition. Its arguments remain
   separate visits. A misplaced directive after a declaration or a
   mismatch with the ordered import index produces `Error`.

   The alias identifier, alias uses, qualifiers, namespace and metadata
   targets still require site answers. Both entry points ask the provider
   about every invocation. `execute_bound` also asks about the terminal
   names covered by the import variant.

   The name traversal covers a superset of SimpleName sites. It visits
   identifier tokens, generic names once at the head plus visits within
   their arguments, implicit types and contextual forms such as `nint`,
   `nuint`, discard tokens, and `notnull` or `unmanaged` constraints.
   Declaration identifiers also need
   an explicit answer. Use original source IDs for named types and aliases.
   Return `Name::Other` for a known non-reference, a symbol with no source
   type in this compilation or a confirmed null symbol. Never infer a type
   from spelling. The invocation callback distinguishes reduced calls,
   ordinary extensions, C# 14 groupings and calls without a source edge.
   A positional pattern such as `input is B(P(_))` visits both type names.
   The pattern context follows nested arguments, parentheses, tuples and
   lists. It ends at an expression boundary. In `Real(P(_))` both calls
   require bindings. The unescaped `nameof` operator also requires an
   invocation answer, even when the parser reports a recursive pattern.
   Use the supplied site and byte range to classify that answer.

   After ordinary lookup, binding the receiver and arguments, and selecting
   one complete accessible tier, use `Visit::static_extension` for a simple
   positional static call. This checks the actual member identifier (ASCII,
   optionally verbatim), argument count and passing modes before using the
   [shared query](../architecture-source-graph/README.md#static-extension-calls-in-a-bound-scope).
   A known ambiguous result contributes no unique source edge. External
   interface conversions require independent evidence.

   Return `Err` for missing or unsupported semantic answers. The traversal
   retains the first site error with its location and continues visiting
   later sites. An error discards the entire projection. Conditional
   reference scopes are unsupported. The caller must never use an empty
   success or `Other` for unknown semantics.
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
selection, declaration eligibility, the source import decision given
the bound target and directive kind, source ID and alias projection,
ordered segment matching given the file and span facts, extension targets, lexical
containment, the Main signature test, vacuous and nonempty reference
classification, source ID bounds, positional modes, propagation of pattern
roles and the call decision given the syntax facts, exact allowance and
the final decision over one flag per candidate. It also proves that adding
references cannot undo an existing non-test use or a runtime exemption. Enumeration, file decoding, syntax extraction,
semantic facts including import resolution, symbol interning, joins,
witness sets, ordering and rendering remain trusted. The lower-level
`METHOD.execute(&files, resolve)` accepts complete bound rows and trusts their in-file coverage. The
[traversal tests](tests/traversal.rs) use actual temporary files and typed
site answers. The [policy tests](tests/production.rs) exercise the row
interface. These interfaces cannot detect an incorrect semantic answer for an
otherwise valid site. The parser's node coverage and lexical containment
are tested boundaries. The assertion requires a sound decision on the
selected inputs and an actual runner call. A complete census additionally
requires every relevant site to resolve.

Run the registered build and tests with the pinned toolchain in this directory.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -j2 -- -D warnings
cargo test --locked -j2
cargo build --release --locked -j2
```

The [workflow](../.github/workflows/architecture-type-census.yml) verifies
the same decision module with the repository's pinned Verus.
