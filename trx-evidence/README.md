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

## Proof and input boundaries

The operators and command execute the functions in [policy.rs](src/policy.rs).
Verus checks the byte comparisons, summary and result classification, count
fold, ordered optional counters, guarded skips, method selection, missing
identity precedence, aggregate verdict, first missing assembly and bounded
default-attribute insertion. The proofs take the decoded observations as
inputs. File enumeration, byte decoding, XML, numeric conversion, casing,
identity collection, string construction, diagnostic positions and I/O are
outside these proofs. The test runners also have their own status proofs.

Element selection uses local names. Only unqualified attributes supply TRX
fields. The reader handles UTF-8, UTF-16, UTF-32, ASCII and Latin-1. It
does not fetch external entities. Internal attribute defaults support ASCII
qualified names and a bounded expansion. Explicit attributes take precedence.
Unsupported declarations can be rejected. Compatibility testing covers
specific inputs and diagnostics, without a general XML equivalence claim.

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
