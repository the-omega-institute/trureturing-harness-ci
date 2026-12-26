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

## Declaration and entry sites

For a strict declaration index call
`binding::declarations(sources, implicit_usings, references)`. For executable
discovery use `binding::entry_sites` with the same inputs. Call either
query once on the complete ordered selection, including libraries.
Pass decoded source texts and the caller's
explicit synthetic global imports. [Entry discovery](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionSourceGraph.cs#L315-L327)
includes System.Collections.Immutable among eight imports. The
[type census](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionTestOnlyTypePolicy.cs#L225-L236)
has seven. The synthetic tree supplies bindings only.

The caller must supply the distinct visible top-level metadata type names,
including CLR generic arity, from its authenticated reference set. An
example is `System.Threading.Tasks.Task` followed by a backtick and `1`.
Resolve assembly and reference conflicts before passing this list. The
library rejects duplicate names and missing targets. It cannot detect a
missing assembly that would introduce an additional candidate. Keyword
types require the corresponding metadata entry. No machine search, archive
or implicit framework catalog supplies missing facts.

The declaration binder decodes verbatim and escaped identifiers, validates
Unicode identifier categories and removes formatting characters for name
comparison. It preserves case and combining marks.

The first pass indexes declared classes, structs, records, interfaces,
enums and delegates across all files. An original definition has a
compilation-local ID, ordered parts, a containing ID when nested, a qualified
display and type parameters. Compatible partial declarations share an ID.
Ordinary classes with matching owner, decoded name, arity and type
parameter names also share an ID when one or more declarations omit
`partial`. The original semantic query can return that symbol even with
duplicate-definition diagnostics. Keep every declaration site, including
those outside candidate roots. Incompatible kinds and unsupported
parameter mismatches produce diagnostics with both locations.

Use only active type modifiers. Literal `#if true` and `#if false` guards
inside a modifier list must be balanced. Reject alternative branches,
nonliteral guards and any active `file` after `partial` before assigning
an identity. The supported order is `file partial`.

Group top-level declarations in input order before resolving any imports.
A compatible class part joins an existing file-local group in its source.
Otherwise an ordinary part uses the ordinary group. A `file` part can join
that group only if its first declaration was in this same source. In that
case the group retains its original ID and continues to collect ordinary
parts, even from later sources. When the first declaration is file-local,
an ordinary part in another source can form a separate group.

Only the declaring source can see a file-local group. Final lookup there
prefers that group. Elsewhere a separate ordinary type or a referenced
metadata type can still be visible. Nested types inherit their enclosing
ID's visibility, including when a later part supplies `file`. The
`file_scope` field expresses effective visibility.

Resolve a global using alias in its declaring source. An alias for a
file-local named type, including a nested type or a constructed file-local
definition, is usable only in that source. Its declaration still participates
in alias conflicts. In another source, lookup can continue to other imports.
For an ordinary type such as `Box<Local>`, the global alias keeps the
original argument identity even if another source defines its own `Local`.
This does not expose the argument by its simple name. A global static
import of a type containing a file-local component is rejected. Entry
discovery observes signatures without checking whether the compiler allows
their accessibility or use in an emitted program.

The second pass binds namespace, static, alias and global imports to those
symbols or the supplied metadata. It resolves ordinary Main signatures and
simple C# 14 extension receivers after import binding. Only a literal
`global::` starts at the root. An escaped identifier such as `@global::`
requires a namespace alias. A failed qualification cannot fall back to a
different first component.

Compare `Target` values within one compilation. Imports, receivers and
Main's `return_type` and `parameter_types` retain each constructed
containing type, ordered arguments, parameter owner and ordinal, and array
layers and ranks. Use `original_definition()` to discard the construction
of a named type only when the consumer asks for that projection. For
example, `Box<int>.Elem` and `Box<string>.Elem` share a definition.
Importing both boxes with `using static` makes an unqualified `Elem`
ambiguous. Repeated imports of the same construction agree. Displays
escape reserved identifiers and render multidimensional ranks as in
`string[*,*]`. The display is never an identity key.

### Executable discovery

The [entry query](src/binding/entries.rs) returns every ordinary static
Main overload in source order, including static extension methods, and a
site per global statement. Locations use the original path and UTF-8 byte
offset. It does not select a winning signature. #1027 owns project
inclusion, executable ownership, sorting, first missing project and
the final ordered assertion. Instance methods stay available in the
strict declaration index. Only active modifiers count inside balanced
literal `#if true` and `#if false` regions. Unknown guards fail the query.
For a traditional extension the first parameter contributes its type and
passing mode. The entry display omits the single receiver keyword in
either modifier order and preserves the passing mode. For a scoped value
the query binds the underlying parameter type and its dependencies. The
display distinguishes `scoped T` from `T`, `scoped ref T` and
`scoped ref readonly T`. The projection does not validate ref safety or
the legality of a program entry point. An extension block includes the
receiver mode in its grouping, as in `E.extension(ref int).Main()`.
The strict query retains its original modifier and grouping rules.

Both queries parse all sources and index all source types before resolving
names. Every global import and the entire synthetic tree apply to the entry
query. Local imports are bound outside-in along lexical parent scopes,
once per region. Two blocks declaring the same namespace have separate
imports. Roots include the scopes of global statements and all parts of
entry owners. Dependencies include containing types, base declarations,
signature types, constructed owners and arguments, array elements and
selected extension receivers. Each reached declaration activates all of its
parts. A failed type argument still leaves the resolved definition and
sibling arguments in the dependency set, including when an active alias
fails to bind. A successful alias contributes its target dependencies on
use. A local import in an unrelated region cannot preempt the caller's
assertion. Syntax errors and incompatible declarations invalidate the
index. Compatible repeated classes follow the same grouping rules as
the strict query. Relevant errors remain ordered and no partial result escapes.

The entry query resolves simple source class inheritance for unqualified
nested type lookup, nearest base first. Nested accessibility is computed
per definition before import lookup. An omitted modifier inherits explicit
access from other parts. With no modifier on any part, members of an
interface default to public and nested class members default to private.
Both `protected internal` and `internal protected` denote the same access.
Combining either with a separate `internal` part is a conflict.
Restricted and conflicting access fail lookup.
Implemented interfaces do not supply inherited class members. Cycles,
competing bases, unavailable metadata inheritance, constructed class
bases and base lists on nested or generic owners are outside this
projection and produce diagnostics.
The strict query keeps its own base rules and validates every local import
and receiver, including those outside the entry dependencies.

### Strict declaration consumers

* #1028 can associate all Main facts with any part by `owner`. A nested
  source type and a framework type with the same simple name have distinct
  identities. Only a direct System.String array element satisfies the
  string-array fact. A Main in an extension block has a grouping ID after
  the source definitions. Find this ID in `extensions` to recover the
  receiver, qualified grouping display and source container. Groupings
  are local to individual blocks and never source type candidates.
* On failure the result contains ordered diagnostics and no partial index.
  Keep the entire diagnostic text. The fixture graph and declaration query
  have different domains. Do not use one to recover a failed query on the
  other.

### Missing namespace imports in a type census

Use `binding::census_declarations` once for the entire ordered selection.
Its `CensusReferences` provider supplies the public types and occupied
roots from the **same authenticated framework and application files**.
Include namespace roots and global names of every arity and accessibility,
including exports and forwarders. Exclude nested names and mere type
references. Preserve case. The graph rejects empty projections, malformed
roots and missing coverage of public names. The caller must establish
completeness. A public list cannot reveal a missing private definition,
export or assembly. Neither strict declarations nor entry discovery uses
this negative lookup.

Only an unconditional, ordinary namespace import at file scope can
produce `NoSymbolReason::MissingRoot`. The graph first indexes all
selected sources. It conservatively excludes roots mentioned by aliases,
types of any arity (including file-local types), namespaces or metadata.
Global, static, alias, nested and qualified-root directives keep their
ordinary binding requirements. A bound prefix followed by an unknown
suffix cannot establish root absence. Unknown bindings still fail.

The census checks each candidate segment and the spelling of top-level
declaration roots and aliases. A supplementary Unicode scalar, literal
or escaped, can split an identifier in the compiler and leave a binding
on its prefix. Reject it before dropping format characters. Reject bare
`__arglist`, `__makeref`, `__reftype` and `__refvalue` as identifiers.
Verbatim spellings such as `@__arglist` and supported BMP identifiers
such as `Lost.Δ.One` retain their original UTF-8 spans.

Read bound directives from `declarations().imports`. A proven absent
directive appears only in `no_symbols()`, once per identifier in file
and byte order. Match each record exactly once using `no_symbol` with
the original file path, borrowed text buffer and parser node from that
buffer. The record identifies the directive and the half-open UTF-8 byte
range of this identifier. The caller retains responsibility for pairing
each node with its buffer. Reject mismatched, missing or unconsumed
records. A match discharges only this identifier. `Ok(None)` leaves the
name to ordinary binding. Continue querying later names and calls in the
same file, including uses of the same spelling. Keep failures in order.

### Positive type evidence

For a consumer that needs one confirmed use of a source type, pass the
selected source and its original identifier node to
`Declarations::type_witness`. A successful result is the original type
ID in this compilation. Check the candidate ID and the non-test path in
the caller. An error supplies no evidence of either use or absence. Keep
the strict name and invocation queries for complete results.

The query covers a nested class's self-typed field, a nullable interface
parameter, the last component of a two-part object creation or switch
type pattern, and an identifier receiver of a method call or switch arm
value. It requires a direct type in the current namespace or the exact
nested self type. The receiver alone establishes no method binding.
Unknown inherited scopes, conflicting names, conditional code and
unsupported syntax cannot supply evidence. Values can shadow a receiver
or pattern without shadowing a type-only position.

Supply public top-level interface names from the same authenticated
inventory through `CensusReferences::public_interfaces`. Preserve CLR
arity. The default supplies no interface evidence. Ordinary queries are
independent of this projection. The production Verus policy checks the
interface or enclosing-record condition, rejects competing local values
in expression contexts and preserves the selected ID. The syntax walk,
scope and member inventory, binding of bases, node pairing and reference
authentication remain trusted inputs.

### Individual name and invocation queries

The [type policy](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/ProductionReachability/ProductionTestOnlyTypePolicy.cs#L120-L175)
queries each simple name separately from each invocation. Keep the strict
`Declarations` index unchanged while querying it. Pass the selected
`Source` and a node parsed from that exact text with the same C# grammar.
The caller owns this pairing. The graph checks the path, selected text,
span and root. Each type part retains its lexical scope. A site locates
syntax in that scope and cannot identify the symbol on its own.

* `simple_name` takes an identifier or the entire generic name. It
  distinguishes declaration tokens, namespaces, types, type aliases and
  supported method names. Resolve each segment independently. In
  `N.Box<X>.Item`, query `Box<X>` to retain the application and query
  `Item` to retain its constructed owner. For either a type or an alias
  to a type, project only `Target::Source` from `original_definition()`
  into a source reference. The consumer takes the final source type of
  a static or alias directive directly from `imports`.
* A simple identifier in an explicit type position can refer to a
  restricted nested declaration. Each restricted level must belong to a
  type in the use site's lexical chain. The chain uses source identities
  across partial declarations. A primary constructor parameter skips the
  declaring type's body. A nearer declaration wins before access is
  checked. The use must be outside inactive or uncertain conditional
  regions. Inside a conditional, only the parsed first arm of a literal
  `#if true` can supply evidence, and every enclosing guard must also
  hold. Opaque alternatives provide no evidence.
  Unresolved inheritance, generic owners, attributes, base lists,
  receivers and imports cannot use this rule. The caller must separately
  establish that the source path qualifies as a production reference.
* `invocation` takes the whole invocation expression. It binds an ordinary
  static method on a named source class, including access through a type
  alias or namespace. Arguments must be positional string, character,
  Boolean or decimal Int32 literals with known metadata and exact parameter
  types. A call with no arguments is also supported. `F.Id("x")` can
  contribute a type reference through `F`. The ordinary method contributes
  no extension edge. An exact collision retains all equally good candidates
  and contributes no method edge.
* A primary constructor parameter type sees the declaring type's own
  type parameters, then the enclosing scopes. This order also applies
  inside constructed arguments. Lookup skips the declaring type's body
  and bases. An ordinary constructor belongs to the body.
* An unescaped `field` at the start of a receiver in a property accessor
  or expression-bodied property requires backing field lookup. The
  query reports an unsupported value receiver before type or alias
  lookup. An escaped `@field`, a qualified type such as `N.field` and
  a property initializer retain ordinary lookup.
* In expression context the graph conservatively checks possible local
  declarations across the file, members of enclosing types, primary
  parameters on other parts and open static imports. An unrelated local
  with the same name can therefore cause an error. Type positions use
  type lookup, including a separate scope for base lists. Conditional
  scopes, unresolved method groups, general value or inherited lookup,
  extension dispatch and implicit argument conversions remain outside
  these queries. Propagate an error with the caller's original path and
  byte offset. Never turn an unsupported query into a null symbol.

The reference inventory is a caller input. Supplemental assemblies can
change which imports bind. A successful comparison using extra metadata
does not establish the historical runtime reference set.

### Static extension calls in a bound scope

Use `Declarations::static_extension_call` for C# 14 static methods after
ordinary member lookup. Supply a bound receiver, the complete tier of
accessible extension containers, a decoded method name and positional
arguments in source order. These inputs must belong to the same compilation.
The caller establishes static dispatch, scope, receiver identity and
argument types. A receiver must match the declared receiver exactly.
Base and interface receiver conversions are outside this query.

For `Argument::Value`, supply the closed interfaces implemented by the
source type. The original definition determines whether conversion is
allowed. An active `ref` on any struct part rules out boxing, including
for constructed instances. A type with unknown eligibility can match
only by identity. Use `Argument::MetadataValue` for external arguments
with independently established implicit interface conversions. Include
only targets with a known boxing or implicit reference conversion.
An interface implementation alone cannot establish either. An `out`
argument requires identity.

Verus checks the use of eligibility and mode facts, both arities, every
position and occurrence count. The parser, modifier extraction, source
identities, supplied interface and metadata conversion facts and candidate
collection remain trusted.

A supported tier has one parameter signature for the given name, arity
and argument modes. The result retains the source site, extension group
and enclosing class. The type census needs the enclosing class ID and
the caller's lexical chain to distinguish external uses from self-calls.
Equal candidates yield an ambiguous result with all sites. Missing
matches, unsupported same-name members and overloads requiring ranking
return errors. An unrelated unsupported method does not block a query.

### Member queries on a bound receiver

`Definition.members` retains source occurrences in input order, including
overloads, individual field declarators and property accessors. The index
does not synthesize an implicit constructor or backing fields. Accessor
sites point at their accessor or arrow. Use `exact_static_call` with an
already resolved receiver and ordered argument types from this compilation.
The supported calls use identity conversions for positional value
arguments. `static_property` covers expression-bodied static properties.
Both queries require accessible public or internal members of a top-level
non-generic class without a base list. The caller owns receiver binding,
argument typing and the calling path.

A unique applicable occurrence yields `StaticBinding::Bound`. Equally
applicable duplicates yield `StaticBinding::Ambiguous` with all sites.
This represents a null member symbol. The qualifier may independently bind
to a type. Unsupported same-name members, unresolved signatures, missing
exact matches and unsupported receivers return an error. A failed member
query cannot supply an empty reference set. A signature outside the
supported subset does not invalidate unrelated declarations or Main sites.

The strict query checks simple base names on a class that declares Main.
General inheritance, arbitrary member signatures and method bodies remain
outside its scope. Use the individual queries above for supported
occurrences. Unsupported contexts include conditional type declarations,
nested file modifiers, inherited name lookup, nonlexical private access,
implicit generic owners of nested types, unbound type arguments, array
aliases, generic or partial Main methods and unsupported parameter
modifiers.

The #1028 traversal owns lexical attribution and visits the entire input.
It still needs general expression binding, overload resolution and
extension scope discovery under #1044. An unresolved site invalidates the
whole census. Keep the first error message on the observation that
supplies the identity and status.

## Verification and delivery

The [workflow](../.github/workflows/architecture-source-graph.yml) runs
formatting, Clippy, locked tests and a release build on Linux x64, Linux
arm64 and macOS arm64. It runs strict Verus on Linux x64 and macOS arm64.
The registered test unit is `architecture-source-graph-tests`.

`src/policy.rs` is the production code for definition selection and suffix
exclusion, exact receiver/name/parameter matching, uniqueness, result and
access compatibility, projection of bound declaration indices to paths,
and required or forbidden membership. For declaration binding it checks
class and partial compatibility, ordered declaration grouping, metadata
fallback, local precedence, global import restrictions, alias visibility
by source identity, ordered retention of exact member matches,
ambiguity, literal global qualification, using target categories,
agreement of imported candidate IDs at one lookup level, guarded
modifiers, the order of active `file` and `partial` modifiers and the
direct array element condition. The entry projection verifies static
filtering, receiver position, scoped value eligibility, aggregation of
accessibility across parts, visibility from those facts, global import
retention and the complete path from each chosen lexical scope to the
root. For use queries the production checks require both local and member
clearance for an unqualified receiver and reject named, by-reference or
encoded literal arguments. Verus also checks exact backing field spelling
in the supplied property context and which body to skip for a primary
parameter. The syntax walk supplies the contexts and enclosing type IDs.
For census imports Verus checks the reference coverage decision, the
missing-root decision, rejection of reserved tokens and four-byte UTF-8
sequences in decoded names, and the directive and end offsets of a
selected segment. Keyword classification and decoding are trusted.
The construction of the root sets, path and start lookup, and
source and metadata authentication are outside these proofs.

The proof trusts parsing, node and buffer pairing, shadow and literal
classification, modifier extraction and position collection,
escape decoding, scope and delegate lookup, member extraction,
applicability flags, constructing and interning targets, propagating
visibility to nested types, reference authority, selecting dependency
roots, inheritance graph construction, member resolution, sorting,
diagnostic rendering and runner integration. The small graph scans
declarations per reference. Full reference census performance remains
unverified.

The [#459 evidence](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459)
is a fixed comparison only. The canonical 53-row TRX SHA-256 is
`c18262b0844a9d6954a6ec61539521900f436d540a43ff1b0d84172bc8af4cfe`.
It records three successes and supplies no failure or memory baseline.
This library has no release or host selection. Before runner adoption,
reverting this component and its registrations restores the previous
build surface. Preserve unrelated registry entries.
