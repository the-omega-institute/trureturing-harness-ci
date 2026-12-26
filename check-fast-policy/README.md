# Native check-fast assertions

The [check-fast runner](../admission-check-fast/src/lib.rs) resolves the
source overlays, decodes the files and checks the host's exact filter against
`required_filter()`. Use `Material::relative_path()` for the three source paths.
Pass their decoded text and the host `Makefile` to `selected(Inputs)`. Never
substitute an empty string for a missing file. The Make assertion drops empty
pipe-separated segments after trimming the overall value.

Call `case.execute(text)` for each returned pair in order. The wrapper check
runs first, followed by the diagnostic comparison, symbol coverage, marker
count and Make check. Each `Observation` carries the display name, original
test ID and outcome. An error preserves the first failing assertion in that
case and leaves subsequent cases runnable.

The RS0030 case constructs its own positive and negative diagnostic examples
from marked lines. They exercise the validator only. A compiler run needs
separate evidence. This library runs no external commands.

## Validation boundary

The [pinned source pack](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/solution-source-v0.1.0-alpha.3.pr.896)
contains tree inputs at commit `9f4354443e8c3688fbbcc0266b1744ca8f4c9030`.
The required symbols, case names and filter literals follow those assertions.
The [historical suite](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/admission-check-fast-v0.1.0-alpha.1.pr.934)
supplies independent comparison data. Neither is a build or runtime input.

The registered test operation runs locked Rust tests and strict Verus on
[the production decisions](src/policy.rs). Verus covers equality, ordered
diagnostic rows, error conditions, membership, counts, first mismatch,
filter requirements, path-check precedence, symbol lookup, conditional
expressions, matching directives and text display windows. It also checks
line boundary projection, directive whitespace, the disabled arm scanner
on projected bytes, its nesting transitions and mask bounds. The lexical
projection keeps byte offsets stable for NUL and U+FEFF. Verus classifies
Unicode format characters relative to lexer-supplied identifier spans.
It checks the delimiters around the complete condition and the short
escapes used for string differences. Rust decodes identifiers, projects
parsed nodes and line spans, extracts diagnostics with a regular expression
and renders messages from original source spans.
The native tree-sitter C# grammar and parser require a C compiler at build
time. They are trusted syntax inputs. General Roslyn recovery and arbitrary
diagnostic rendering are outside the proof. Unresolved syntax or an unmapped
argument kind yields `FailureKind::UnsupportedSyntax`. Treat this as an
incomplete comparison and do not certify or switch the suite on that basis.

From the repository root with the registered tools installed, run
`mise exec -- .chrono-harness/bin/chrono-harness check` on a clean candidate.
The library has no installation step or persistent state to roll back.
