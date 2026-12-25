# TRX evidence for successful test runs

Both admission operators call `trureturing_trx_evidence::report` only after
a successful test process. The library reads the invocation directory
directly. The independent command accepts one operation.

```sh
cargo build --release --locked
target/release/trureturing-trx-evidence verify-trx --results-directory "$results"
target/release/trureturing-trx-evidence verify-trx --results-directory "$results" \
  --required-assembly StrataLint.ArchitectureTests
```

## Contract

Keep the directory enumeration order and read top-level `*.trx` files.
Within each run, require a unique successful summary and counters, collect
unique result IDs, then check outcomes, counts and local definitions.
Check all messages and the method identity of each executed definition.
An infrastructure hang guard in a skipped result stays unresolved until
all files pass the local checks. A load failure takes precedence. Zero
executions also fail.

Without an assembly option the count is the sum of executed rows. Each
requested assembly instead counts distinct pairs of the original assembly
stem and the short class plus method name. Compare assembly names using
ordinal casing, preserving case when deduplicating pairs. Report each
requested assembly in order up to the first missing one. Failures use
stderr and exit 2. The command neither starts another verifier nor modifies
test results.

These rules preserve historical limits. An empty identity attribute is
present. Multiple definitions for one successful result can contribute
different methods or assemblies. The count alone cannot certify an
independent result for each method. The total uses the original unchecked
signed 32-bit sum and tests it for equality with zero.

## Proof and input boundaries

The operators and command execute the functions in [policy.rs](src/policy.rs).
Verus checks the byte comparisons, whitespace retention, summary and outcome
classification, first missing or duplicate result ID, position lookup and
local definition coverage. It checks the success count, optional counters
in order, ordered guard selection, method selection and identity precedence.
It also checks distinct method counts per requested assembly, the signed
count fold, deferred verdict, first missing assembly and the insertion
budget for default attributes.

The inputs to these proofs include decoded values and interned keys.
The reader interns result IDs by exact string equality within a file. It
interns method pairs and folded assembly names separately across files.
File enumeration, XML decoding and projection, integer parsing, string
interning, character casing, method key construction, calls between stages,
diagnostic formatting and I/O remain outside the proofs.

Element selection uses local names. Only unqualified attributes supply TRX
fields. The reader handles UTF-8, UTF-16, UTF-32, ASCII and Latin-1.
It keeps CDATA and ordinary whitespace separate and respects inherited
`xml:space`. Internal attribute declarations match the lexical qualified
name before local-name projection. Explicit attributes take precedence.
The reader bounds expansion, supports a subset of internal declarations
and does not fetch external entities. Compatibility tests cover specific
documents and failure streams. They do not establish XML equivalence.

The test assembly projects still require their original SDK and CLI
dependencies. The independent verifier has no such dependencies.
Restore a previous installation by selecting its complete original profile
and rerunning the same Make target with a new invocation directory.

## Verification

From this directory, with the repository's pinned verifier available, run

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
"$(mise which verus)" --crate-type=lib --no-cheating --no-external-by-default \
  src/policy.rs -o "${TMPDIR:-/tmp}/trx-policy-$$.rlib"
```
