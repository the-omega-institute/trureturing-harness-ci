# Admission check-fast

The [host Make target](https://github.com/the-omega-institute/trureturing/blob/2d07d4536a2357e877bb01b9088810b550361749/Makefile#L238-L241)
runs `trureturing-admission check-fast` in the repository root. This
installation serves that command alone. It requires Git on PATH and a
writable temporary directory for private repository fixtures.

## Build and distribution

Use the [check-fast workflow](../.github/workflows/admission-check-fast.yml)
with the pinned Rust toolchain and Git. Build from this directory.

```sh
cargo fmt --check
cargo test --locked -j2
cargo build --release --locked -j2
target/release/package-check-fast /path/to/tools-226.pack /path/to/trureturing-admission-linux-x86_64.tar.gz
```

Supply the [Harness CI source pack from #896](../solution-source/README.md#locked-builds-with-yamldotnet-1812)
and a new archive path for the target platform. The packager verifies SHA-256
before indexing the bytes in a private bare repository. It extracts only the
[reference inputs](inputs.txt) at `9f4354443e8c3688fbbcc0266b1744ca8f4c9030`.
The archive contains the native executable, source license, selection from
the source Makefile and four data files. The C# files are inputs to syntax
and diagnostic assertions. Building and running require no managed code.

## Execution and recovery

The [original driver](https://github.com/the-omega-institute/trureturing-harness-ci/blob/b9d670879cb1e5a3bb254741519985322d798c6f/ci-detect/src/check_fast.rs)
defines filter parsing and overlay precedence. The host Makefile must declare
the published selection exactly once. The selection must cover all four
required expressions. The Make assertion uses the same Makefile contents.
The Makefile, installed filter and source inputs must be readable regular
files or links to them. The command checks each opened file before reading
it. A FIFO with no writer fails preflight without waiting for a writer.
For the four source inputs, local files override packaged sources.
If a local path is missing or a link is dangling, the command uses the
packaged source. If `tools/StrataLint.sln` resolves to a regular file,
all four local sources are mandatory and no fallback applies.

The architecture checks use `global.json` as a repository root marker.
The command reads it first among the four sources. Its contents do not
select a test or an SDK. Invalid SDK configuration and unavailable SDK
versions could stop the historical .NET CLI before any assertion ran.
These SDK startup errors do not apply to the native command.

Run 21 [capacity assertions](../check-fast-capacity/README.md) in their
original order, followed by four [architecture assertions and the Make
case](../check-fast-policy/README.md). A failed assertion prints its name on
stderr and its original diagnostic on stdout. Later cases still execute.
Exit 0 requires 26 distinct, ordered, resolved passes. An assertion failure
returns 1, including unsupported syntax. Usage, missing inputs, incomplete
execution, execution faults, stdout write failures and report publication
errors return 2. If only stderr is unavailable, the assertion diagnostics
and totals still go to stdout and the assertion failure still returns 1.

Only a nonempty `TEST_RESULTS_DIRECTORY` requests a report. Each such call
retains a new `invocation.*/canonical.trx` using the
[shared writer](../trx-writer/README.md). It measures each actual call,
including failed assertions. Exit status is determined from the in-memory
results. No report is read or used for selection. Existing reports remain
untouched. After interruption or a write failure, rerun in a fresh invocation.

Strict Verus checks filter decisions, identity uniqueness, ordered coverage
against the selected plan, the in-memory verdict, the passed count and
agreement with the writer's total, passed count and success flag. The
source identities require comparison with the original suite. External Git
behavior, file access, decoding, projection into those decisions, console and
XML serialization require separate checks. The syntax implementation does
not promise arbitrary Roslyn error recovery. The reference for differential
checks and rollback is
[the historical operator](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/admission-check-fast-v0.1.0-alpha.1.pr.934).
Restore the previous host version and platform digests to roll back.
