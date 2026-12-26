# RepositoryContract selector

Run this Unix selector in the consumer checkout. The [registered project](https://github.com/the-omega-institute/trureturing/blob/31fce4e1080a33d074235c060d97c0cdb0a4079c/Meta/engineering-projects.json#L590-L610)
has four [linkage assertions](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.RepositoryContract.Tests/CliVerbLinkageTests.cs).
For a historical run, use the matching `trureturing-admission` executable
and `callers.json` in the same directory.

```sh
project=StrataLint.RepositoryContract.Tests
trureturing-admission project-test "tools/tests/$project/$project.csproj"
trureturing-admission project-test "tools/tests/$project/$project.csproj" \
  --filter 'FullyQualifiedName~DepositWorkflowInvokesRegisteredFreezeCommands'
```

## Observations

The working directory supplies the checkout. The deposit, emission and release
cases each run the corresponding `make -n` target (`deposit`, `emit` or
`scribe-release`). Use a trusted checkout and Make installation. A dry run
can evaluate Make expressions. Each invocation has the
[CaptureText](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/TestSupport/StrataLint.ProcessTestSupport/TestProcessRunner.cs)
limit of 65,536 bytes per stream and a ten-second deadline. A failed command,
timeout, invalid profile, wrong invocation or broken linkage fails its case.
The issued-asset check examines the URL prefix and checksum syntax of each
selected TOML entry. It does not download or run a referenced release.

The scanner reads the root Makefile, `tools/Makefile` and shell callers under
`tools/scripts` and `.github/scripts`. It joins continuations, classifies
StrataLint and Scribe commands, and records the original line of each
invocation, including forwarded array literals. It uses the producer fallback
only when both producer paths are absent. An incomplete checkout stays visible.
A nondirectory at `tools` has neither optional child. A dangling link at
`tools/Makefile` itself is a caller read error. Valid file links are read
through their original names. Checkout text uses one UTF-8, UTF-16 or UTF-32
signature when present and UTF-8 otherwise. The regex word categories apply
to UTF-16 code units, so a join control is a delimiter. The scanner inspects
the preceding character without consuming it, including between adjacent
forwarded arrays. The reader checks
the opened descriptor and rejects nonregular inputs without waiting for a
FIFO writer. Directory cycles fail the scan. The command vocabulary and case identities
follow the pinned version. This is a static reference check with a specific
grammar.

## Historical inputs

The [allowlist](inputs.sha256) names each file with its SHA-256 at
[the sole source revision](https://github.com/the-omega-institute/trureturing-tools/tree/0fec2a109572746575deca258deb22cbe4aa9116)
under [Apache-2.0](LICENSE). The [workflow](../.github/workflows/repository-contract-project.yml)
runs the native checks without fetching Tools or publishing a selector.
For offline replay, `prepare-callers` reads an existing source archive as
data and verifies the listed inputs before writing a new `callers.json`.
The original installation contains three files.

| File | Purpose |
| --- | --- |
| `trureturing-admission` | Rust selector, assertion logic and [TRX writer](../trx-writer) |
| `LICENSE` | Checked against the source license byte for byte |
| `callers.json` | 98 unmodified UTF-8 caller texts and 19 extracted command names |

The [project resource rule](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.RepositoryContract.Tests/StrataLint.RepositoryContract.Tests.csproj)
selects `tools/Makefile` and 97 shell files, excluding
`tools/scripts/workflow/playbook-workflows.sh`. The JSON key for
[CliApplication.cs](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/StrataLint.Cli/Commands/CliApplication.cs#L81-L125)
stores only newline-separated handler names. The deposit and linkage cases
use those keys. The other Scribe vocabulary comes from the linkage assertion.
The producer and installed reader both check the canonical JSON digest.
No managed assembly, executable script or source archive is installed.

## Reports and verification

Exit 0 prints the assembly evidence and executed count. Exit 1 means at least
one selected assertion failed. Invocation, input-bundle and report errors
exit 2. An empty selection writes an empty report and exits 2. Set
`TEST_RESULTS_DIRECTORY` to retain a fresh `invocation.*/canonical.trx`.
The DLL basename is a logical identity. Existing reports remain untouched.
Without a results directory, temporary reports expire at command exit.

The filter and process capture adapt the native-cache-project implementation.
Run `cargo test --locked -j2` in this directory. Rust tests supply a Make
double. The production [Verus policy](src/policy.rs) verifies byte and
filter predicates, selector shape, fallback, BOM selection, checksum characters, exact
invocation alternatives, linkage counts and verdicts. The proof assumes
the observations supplied by the Rust parser and runner. It does not cover
source acquisition, I/O, text decoding, extraction, dispatch parsing, the Make process,
the real consumer or report serialization. For rollback, restore the
executable and its matching caller inventory together.
