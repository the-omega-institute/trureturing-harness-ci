# Instruction contract project

This standalone Rust command accepts the installed project from
[the documented selection](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/tests/documented_project_tests.json).
Run it from the consumer directory with its own private installation.

```sh
trureturing-admission project-test tools/tests/StrataLint.InstructionContract.Tests/StrataLint.InstructionContract.Tests.csproj
```

An optional `--filter FILTER` uses the same separate method and display names
as the other native selectors. The four original classes define 49 rows and
41 distinct methods. A passing invocation prints one accepted evidence line
with the selected method count. An assertion or input failure returns 1 and
leaves other rows runnable. An empty selection, invalid invocation, report
failure or failed acceptance write returns 2. With `TEST_RESULTS_DIRECTORY`,
each invocation writes a separate `invocation.*/canonical.trx`.

## Input contract

[The selected assertions](https://github.com/the-omega-institute/trureturing-tools/tree/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.InstructionContract.Tests)
use the invoking checkout. They read the guides, contribution and policy
documents, agent context and two skills as text. Section boundaries and
literal comparisons retain the original spelling and order. A revised host
guide can therefore fail even if it addresses the same topics.

The Markdown rows use the pulldown-cmark event stream with pipe tables.
The selector distinguishes root headings, direct list items, inline code,
paragraphs and examples. The plain text projection omits decoded entities
and autolinks. Each table cell is a separate paragraph. Only the tracked-theorem row asks
[architecture-checkout](../architecture-checkout) for the complete index
and any applicable authenticated tools members. Git records are decoded
strictly before checking the exit status or selecting `D5/`. Only failing
Git commands require UTF-8 diagnostics. The selector reads the existing
tracked D5 files with the shared text decoder, then checks the two anchor
registries against the original declaration and identifier boundaries.
During this query the CLI defers INT, TERM and HUP until the Git group has
been stopped and its direct child reaped, then propagates the signal.
Ignored dispositions stay ignored.
This checks references without compiling or validating theorems.

Three rows read two additional files. When both `Meta/tools-release.json`
and `tools/Makefile` are files, their owner is the checkout's `tools`
directory. Otherwise it is `project-tests/instruction-tools` next to the
binary. A missing or changed input in the selected location is observable.
The [packaging workflow](../.github/workflows/instruction-contract-project.yml)
verifies the digest of the [agent-scripts v0.1.9 release](https://github.com/the-omega-institute/trureturing-agent-scripts/tree/a85cc89a792a8800465fdb91cb95d7d0b0ef2e6e)
and both input digests. The two files match the selected Tools revision.
The package contains the executable, LICENSE, NOTICE and just these text
inputs, both mode 0644.

| Relative input | Consuming methods |
| --- | --- |
| `scripts/agent/batch_pr.sh` | `BatchDepositLaneDocumentsFourArtifacts` |
| `scripts/agent/openproblem/templates/blocks/review-readonly-block.md` | `ReviewSeatsAllowFetchAndAssignedWorktreeBuildsWithoutChangingHeadOrStatus`, `ReviewSeatsUsePinnedReadsAndAskCallerForAnotherWorktree` |

Neither input is executed. The installed command requires no Tools build,
managed runtime, Python, or agent command. It does not register a host
profile or select another project.

## Verification

Run `cargo test --locked -j2` and `cargo build --release --locked -j2` here.
The command tests use a Rust Git double to check the request, input stream,
record and status precedence, and recovery. The selector workflow also
runs the packaged binary on its three agent rows.

```sh
mkdir -p target
verus --crate-type=lib --no-cheating --no-external-by-default src/policy.rs -o target/libinstruction_contract_policy.rlib
```

The production proofs cover the selector shape, ownership choice, literal
polarity, list cardinality, decision table exclusion, anchor results,
identifier boundary, text-event inclusion and shared filter, decoding and outcome decisions over
supplied values. They do not prove Markdown parser equivalence, regular
expression matching, Git or filesystem observations, serialization or
stream delivery.
