# trureturing-ci-detect

Run `trureturing-ci-detect CHANGED_PATHS` from a trureturing Git checkout with the pinned `chrono-ci` on PATH. The command reads `Meta/ci-units.json` and a NUL-delimited manifest. It appends job hits, report and delta decisions, and the SHA-256 of the input registry to `GITHUB_OUTPUT`. The `CI_SELECTION` log records the candidate tree, event purpose and optional `CI_BASE`. Invalid contracts, paths, selector results or output destinations return 2.

The production Verus functions check the exclusive project/command choice and the current job's report, delta and source-delta predicates. Chrono CI selects the named path scopes. JSON parsing, Git tree identity, hashing, filesystem reads and Actions output are native inputs and effects.

Run `trureturing-ci-detect --describe UNIT` from the checkout to append the executable unit’s definition to `GITHUB_OUTPUT`. FILEMAP reads its multiline NuGet lock paths from this JSON value. The command validates the whole registry before writing, preserves the order of fields, and returns 2 for an unknown unit or the reserved `current` section.

The source job calls `trureturing-ci-detect --current judge-recipe` and hashes its stdout when looking up the compiled judge. The command reads the validated `current.judge_build_args` and emits the registered arguments in the shell-quoted form used by the cache, with a final newline.

The separate `trureturing-ci-check current prepare` executable validates the registry and changed-path manifest before preparing the current judge. It reads `CI_CHANGED_PATHS_FILE`, or `changed-paths` in `RUNNER_TEMP`. An exact `true` in `JUDGE_HIT` reuses the cached build. Otherwise the command runs `dotnet restore` with the registered project and `--locked-mode`. It forwards the restore output, emits the CI command and result records, and returns the restore exit code. Invalid input and a missing executable return 2.

`trureturing-ci-check current build-judge` builds the registered judge with `--no-restore`. It charges the job’s `STRATALINT_CI_COMPUTE_BUDGET` through the pinned Chrono CI command and requests shell signal exits so a terminated build is reported as cancelled. Each build emits the judge arguments and classified exit status.

`trureturing-ci-check unit NAME` executes a registered unit under the job’s compute allowance. A project unit invokes the tools test Make target and a command unit invokes Bash with errexit and pipefail. Success appends `unit=NAME` when the job supplies an Actions output file. The FILEMAP job uses the receipt to report completion of its conformance check.

The source job calls `trureturing-ci-check current prerequisite` with its changed-path manifest, optional protected `CI_BASE`, judge cache result and compute allowance. A cache miss restores and builds the judge before running its source check. The command appends `source_status` and `continuation` to the Actions output and returns the original phase exit. The verified classification allows later diagnostics on a judge or infrastructure failure and stops continuation on source rejection, timeout or cancellation.

The FILEMAP job calls `trureturing-ci-check unit NAME --prepare` before initializing its compute budget. A .NET command unit restores the projects next to its registered NuGet locks using the pinned Chrono CI sibling selector. A project unit restores its project and the test evidence project. Restore uses locked mode in deterministic order and stops at the first failed command.

The current job can invoke `current check-delta` for a non-report selection. It validates the registered scopes and the actual changed-path manifest, then reports `not-applicable`. The registered delta predicate implies the report predicate. If the local inputs select a report, this phase rejects the mismatch with exit 2. The report job handles applicable delta checks.

The current job runs `trureturing-ci-check current lean-plan --scope-file FILE` with the pinned C# `trureturing-scribe` on PATH. The job validates the registry and changed paths, then uses its Chrono compute allowance to select affected inputs and write the plan. The plan preserves the Scribe fields and adds an empty `cache_suites` list. After successful planning, `builds_lean` and `needs_lean` are true if any target or program was selected.

The current job dispatches its scoped checker through `trureturing-ci-check current pr-lean --scope-file FILE`. The registry and changed paths select the base argument. A selected delta requires `CI_BASE` and receives `--protected-base`. The checker runs inside the existing Chrono allowance. The check receipt records the raw exit, including exit 3 when only the protected side failed, and its job exit. The scoped checker, Lean report and judge commands still come from the checkout's pinned tools release.

Run `trureturing-ci-check local-unit NAME` from the consumer checkout to run one registered unit locally. Units that need Lean select the checkout's toolchain through the local elan installation. .NET units restore the registered projects before running. A failed preparation returns its exit status and blocks the unit. The unit uses a private 120-minute Chrono CI compute allowance and receives `CI_DOTNET_PREPARED` according to its registry entry. Verus checks that the first preparation failure is preserved and that both preparation stages must succeed to continue.

Run `trureturing-postb-ready LANE PR` from a trureturing checkout with `OP_SCRATCH` set. The host supplies `make pr-watch` and the issued `trureturing-scribe prepare-codex-reviews` on PATH. The command reads the PR head, waits through the host watch, fetches that PR, and finds the last recorded implementation flight in lexical log order. It passes the highest completed numeric attempt to Scribe, writes the watch and rendering logs under `OP_SCRATCH/logs`, and prints `READY` when all three numbered review briefs exceed 5,000 bytes. A missing input returns 11, a failed watch returns 16, and a non-green result or undersized brief returns 13. A failed fetch or render propagates the child exit code.

Run `trureturing-research-search [--repo PATH] ID quick [YYMM[-YYMM]]` or `trureturing-research-search [--repo PATH] ID deep` with `OP_SCRATCH` set. The research checkout selects its positional brief renderer and Scribe search sections through Mise. The first Git worktree selects the Nyx broker. It receives the completed Markdown and writes its normal response, stream and status files under `OP_SCRATCH/results`. Set `OP_SEARCH_SELECTION` and `OP_SEARCH_EXCLUSIONS` to override the two input files under `OP_SCRATCH/briefs`.

The command shares `OP_STATE/gptpro.lock` with the research queue. Lock release and the exit of an external request wake waiting searches. `OP_LOCK_ROUNDS` and `OP_POLL_SECONDS` determine the wait budget. The verifier checks the executed retry decision. The first empty-stream transport EOF permits one immediate retry. Each quota refusal permits another attempt after 600 seconds, up to six quota waits. Each retry moves the preceding broker files into `results/failed`. The final result is `NYX_OK` or `NYX_FAIL` with the broker or lock exit code.

Run `trureturing-review-queue [--repo PATH]` with `OP_SCRATCH` set to consume `gptpro-queue.txt`. Each nonempty row has the form `LANE ROLE ROUND PR`. `OP_GPTPRO_QUEUE` can select another file. For each row the command reads `briefs/review-LANE-ROLE.md`, or first calls the executable in `OP_REVIEW_PREPARE` with the four fields and the brief path. It shares the search operator’s broker selection and request lock, and holds the scratch queue lock while consuming. A failed request leaves its row available for the next invocation. A successful request removes only the same delivered head, preserving additional rows appended during delivery. An empty head prints `QUEUE_EMPTY`.

Run `trureturing-seat-attempt --dispatch-lane-seat HOST LANE ROLE BRIEF WORKTREE` with a session-specific `LANE_FLIGHT_PREFIX` to dispatch a probe, build, or review seat through the host dispatcher. The five role names are `probe`, `build`, `arch`, `qual`, and `tests`. Each role uses a stable 24-hex runner ID. A retry follows the highest numbered attempt for the seat. The operator returns 3 on a dispatcher or runner failure. The runner uses `LANE_RUNS_ROOT` when explicitly configured, then its usual `SSHX_HOME` or `$HOME/.sshx`.

Run `trureturing-seat-attempt --lane-verdicts LANE` with `LANE_FLIGHT_PREFIX` set to the session prefix to read the probe, implementation, and three review verdicts. Set `LANE_RUNS_ROOT` to the flight directory, or use the default `consensus-rnd/sshx` beneath `TMPDIR` (default `/tmp`). The reader displays the latest numeric result for each issued ID. When a seat only has historical named results, it uses the last matching attempt in the locale's glob order.

Run `trureturing-seat-gate NAME WORKTREE CAP SINCE` with the seat waiter's `ps -axo pid=,ppid=,command=` snapshot on standard input. Set `OP_SCRATCH` to the research scratch directory and `OP_NAME_PREFIX` to the optional session prefix. The waiter supplies the Unix timestamp when the seat began waiting and retains its existing gate lock around this call. A grant prints the number of active flights and the requesting seat’s priority and exits 0. A busy physical worktree, full capacity or higher-priority waiter returns its reason and exits 1. Unreadable state returns 16.

The production command calls the Verus-checked `seat_capacity`, `aged_seat` and `waiter_precedes` decisions. Process rows, runner argument rendering, waiter JSON and flight files, filesystem path resolution and the wall clock supply their inputs. The production tests include stale waiter PIDs, duplicate runner rows, a physical path alias and restoration of priority order.

## Formalization directory preflight

The `trureturing-formalization-capacity` archive installs `trureturing-admission`
and its sibling `directory-admission-limit`. From the host root run
`trureturing-admission formalization-capacity D5/DIRECTORY`. This profile
provides only the preflight. It needs Git and the working tree.

The command prints the limit and the direct regular file counts for the
directory and its Blueprint mirror. Generated Blueprint Markdown is excluded.
It exits 0 when both have room for one file, 1 when either is full, and 2
on invalid input, an unreadable limit or an enumeration error. The release
input matches the [pinned directory rule](https://github.com/the-omega-institute/trureturing-tools/blob/72f0b579ffd5c7bcedc034362be6267777b064eb/tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs#L138).
Keep the limit aligned with the enforcement version used by the consumer.
Verus checks the decision to admit one additional file to each count.
Git, path and file metadata, parsing and output remain native operations.

## Research header preflight

The `trureturing-research-header` archive installs `trureturing-admission`
for the research deposit operator. Run `trureturing-admission header-check FILE...`
from the working tree. Use `header-check --dirs DIR...` to reserve one more
file or `header-check --selftest` for the detached directory examples.
The command exits 0 on acceptance, 1 on rejection and 2 on missing arguments.
It does not stage files. A preflight result does not certify a deposit.

The archive installs `header-limits` at
`header-check/tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs`.
This data file supplies the two [issued declarations](https://github.com/the-omega-institute/trureturing-tools/blob/bfcfe857c05f53e83ab9ae44bfef301f3e5f1ba9/tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs#L134-L138).
Keep both aligned with enforcement. The line limit must occur exactly once.
The file check reads the directory limit after locating the target's Git root.
A directory may already have 96 entries and still accept an existing module.
Reserving another entry requires fewer than 96.

Verus checks the six- or seven-line header decision and the inclusive
and exclusive bounds. Git, filesystem enumeration, source decoding, the
import closure and diagnostics are native operations. The historical
project test entry has its own release and fixtures.

The reservation and directory listing counts cover entries observed by
the published listing operations. An unreadable directory can therefore
yield a zero count. The detached selftest decides its result from the five
observations even if Git initialization returns a nonzero status. Neither
case establishes repository integrity.

On GNU Linux the first-line preview retains the installed byte and character
boundaries. A NUL is omitted before the prefix check, with one warning per
affected first line. The missing or ambiguous selftest declaration still
fails both range expansions. The script location and utility names in
these diagnostics are [legacy output labels](https://github.com/the-omega-institute/trureturing-tools/blob/bfcfe857c05f53e83ab9ae44bfef301f3e5f1ba9/tools/scripts/agent/header-check.sh#L169).
The Rust command performs the reads, formatting and range checks itself.
