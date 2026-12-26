# Architecture remote state

This Rust library implements the 13 methods and 16 cases of
[RemoteStateEarlyFeedbackPolicyTests](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/RepositoryIo/RemoteStateIndependencePolicyTests.cs#L10-L293).
It reports the [recognized shapes](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/RepositoryIo/RemoteStateIndependencePolicy.cs#L44-L328)
in inert C# text. It makes no claim about remote reachability. It never
executes source, launches a command or contacts an endpoint.

## Runner contract

Select entries in `CASES` by original identity. Preserve all four revision
arguments and the truncated display of the file argument. The array follows
the recorded invocation start order. The five identity fields come from the
[ArchitectureTests project](https://github.com/the-omega-institute/trureturing-tools/tree/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests)
and the [fixed assembly](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459).
The comparison report SHA-256 is
`c18262b0844a9d6954a6ec61539521900f436d540a43ff1b0d84172bc8af4cfe`.
The library has no report input or output.

```text
runner -> selected Case -> execute(path) -> inspect(path, text) -> findings
       -> first failed assertion or Passed -> Observation
```

The [project runner](../architecture-project/src/native.rs) calls
`case.execute_with(read)` inside the timer for the selected row. The
reader takes the original relative path and returns bytes or a typed
lookup or I/O failure. The standalone `case.execute(worktree_command_tests)`
remains available for callers supplying a resolved path.
Use `case.required_path()` to identify the one input that needs resolution.
The caller owns selection, source authentication, overrides and errors during
lookup. Supply the actual selected path for `WORKTREE`. The other 15 calls
ignore the path and inspect [inert fixture strings](src/fixtures.rs). The
HTTP case inspects the loopback input only after the live-shaped example
meets its assertions. Four theory cases instantiate their own revision.
`evaluate(path)` calls all 16 separately when individual timing is unnecessary.

For the file row each execution reads the selected file anew. On a read
error, standalone `case.execute(path)` returns `InvalidOperation` with the
failing path and I/O message. The project uses `case.execute_with(read)`
to propagate the reader's specific failure kind and message. Syntax
errors are findings, so they can fail the original collection assertion.
An assertion failure preserves its kind and witness. Other cases can still
run. Only `Passed` satisfies a selected case. The runner owns aggregate
status, coverage and optional export. No persistence or installation is
required. Restoring the input takes effect on the next call.

## Syntax and verification

The parser uses the tree-sitter C# grammar and adapts identifier decoding
from [check-fast-policy](../check-fast-policy/src/csharp.rs).
It recognizes a directive word in the original text before processing
its argument. The word must be literal lowercase ASCII. An attached
identifier continuation or Unicode escape prevents a keyword match,
even in excluded text. For example, U+FEFF directly after `#define`
continues the word. After a space it separates tokens. Punctuation can
start an expression directly, as in `#if(false)` and `#if!false`.
The parser keeps the original separator when parsing an operand.
Literal ASCII SUB (U+001A) occupies one space in the parser view used
for directive discovery, active and excluded operands and the final tree.
The spelling `\u001A` remains an escape. Literal values and findings
use the original source spans.

Every active multiline raw string is checked before calls, including
unused constants and UTF-8 literals. The closing line sets the exact
whitespace prefix. A shorter blank line must match the corresponding
prefix. Any bytes after a complete match belong to the literal. Lines
that start inside an interpolation expression use the expression's
own syntax. Excluded text supplies no literals. An indentation error
produces a syntax finding and preserves the recovered string token.

In directive names supplied to `#define`, `#undef`, `#if` and `#elif`,
each decoded character must fit a single non-surrogate UTF-16 code unit.
Letters, letter numbers and underscore can start a name. Decimal digits,
nonspacing and spacing combining marks, connector punctuation and format
characters can also continue one. The grammar sees a byte-width-preserving
view of both the full file and each separate directive argument. In an
argument, literal U+FEFF between tokens acts as whitespace. After a name
character it continues the name, including repeated U+FEFF characters.
The ASCII escape `\uFEFF` is checked as part of an identifier and cannot
start one. The grammar sees spaces for format separators and underscores
for non-ASCII identifier units in operands. At the start of a directive
message or region label, same-width punctuation preserves a validated
boundary if the grammar could absorb the next character into the word.
The resulting spans index the original text.
The parser checks the decoded characters before removing format characters
or looking up the name. Both operands of a condition are checked even
when the first determines the result.

Invocation recognition follows syntax
nodes, method-local declarations and initializer chains with cycle detection.
The parser uses the C# grammar for conditional expressions and to tell
live directives from lines inside comments or strings. It evaluates
decoded `true` and `false` before ordinary symbol lookup. In disabled
text it still reads directives at the start of a line even when earlier
text contains an unfinished comment or string. It rejects unknown
directives and checks symbol syntax without applying disabled definitions,
removals or `#error` effects. Each conditional tracks
the enclosing arm, previous selections, a final `#else` and open regions.
Regions must balance in each arm. Disabled text and conditional directives
are blanked without moving the remaining tokens. The final syntax walk
also rejects active symbol changes after the first code token. Expression,
initializer and array value selection skips comments, directive nodes
and the grammar's separate hash tokens.

A direct generic invocation contributes its identifier. A direct generic
type or receiver contributes no rightmost name. Qualified types retain
their rightmost identifier.

The first pass collects syntax errors. The next pass inspects invocations
in source traversal order. The last checks constructor-based
`ProcessStartInfo` declarations and their argument lists. Original messages,
paths and physical lines accompany shape matches.

The [production Verus unit](src/policy.rs) verifies byte equality, allowed
revisions, dispatch and minimum arity, command sets, the operand scan up to
`--`, HTTP and process decisions over projected facts and the ordering of
count, location and detail checks. It also verifies the first comment
delimiter in a symbol argument, the choice between else and elif, a region
depth transition and direct name eligibility for the projected syntax role.
Given the original leading and closing whitespace slices and whether a
line is blank, it verifies the byte comparison and the four outcomes
for matching, shorter blank, insufficient and differing indentation.
It verifies that SUB projection preserves length, changes each literal
0x1A to 0x20 and leaves every other byte unchanged. It verifies the
maximal lowercase ASCII prefix and the boundary check
given the next character's identifier eligibility. It also verifies
the adjacent colon rule for excluded file directives.
For supplied lexical facts it verifies directive visibility, arm selection,
boundary checks, argument eligibility, symbol position, value selection,
decoded boolean precedence, symbol changes and passive directive names.
For directive identifiers it verifies ASCII eligibility and the UTF-16
range and position rules given the non-ASCII character categories.
It also verifies separator selection given the literal character and
adjacency facts, and the mask bytes and width for two-, three- and
four-byte format characters.

Run locked Rust tests in this directory
and use the [strict workflow command](../.github/workflows/architecture-remote-state.yml)
from the repository root. The native grammar needs a C compiler at build time.

File selection and decoding, tree-sitter parsing and recovery, directive
discovery, stack updates and masking, Unicode category data, escape
decoding, name and literal projection, alias
traversal, URI projection, finding order, comparison inputs and diagnostic
rendering are trusted.
The parser uses syntax only. Symbol binding, helper bodies reached through
other calls, reflection, arbitrary property assignments and generated sources
are outside the recognition contract. Conditional expression nesting beyond
128 levels reports unsupported syntax as a finding. General Roslyn error
recovery, all dialects of System.Uri and exact xUnit formatting on arbitrary
malformed input are unverified.
