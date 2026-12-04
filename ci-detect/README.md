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

`trureturing-admission check-current --changed-paths-from FILE` runs the current admission pass from the installed platform archive. It also accepts `--scope-base SHA` and `--scoped-reports-from FILE`. The native command checks the option pairs, then replaces its process with the pinned managed rules using the original arguments. The consumer supplies the .NET SDK and the repository. `TRURETURING_SCRIBE_PROJECTION` selects the independently installed Scribe renderer. The package builds its managed rules from the exact revision in `admission-source.json`.

Verus checks the option mask transition and the required changed-paths option. The command trusts OS argument and process handling, the published managed assemblies and the .NET runtime. The registered repository rules and rendering behavior are exercised by their own tests and by comparing the actual host.

`trureturing-admission check-source --current [--protected-base SHA]` runs the source prerequisite used by the local gate. Verus checks the accepted argument forms. The managed repository reader validates the protected base and runs the registered source rules with the caller's working directory.
