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

## Run the SL-030 preflight

Build the author tools with `cargo build --locked --release --bin trureturing-judge-surface --bin trureturing-judge-surface-engine` from `ci-detect`. The driver and the candidate ship in separate, single-program archives.

Run `trureturing-judge-surface TREE --engine PATH` when the rule source and scanned tree are separate. Choose the native engine you just built or explicitly installed. Relative paths start at the caller's directory. Only run a candidate you trust. The driver executes that file as a program with the logical worktree root as its sole argument.

Without `--engine`, the only candidate is `TREE/ci-detect/target/release/trureturing-judge-surface-engine`. There is no PATH or adjacent-install fallback. Missing selections and obsolete DLLs exit 64. An invalid tree or execution error exits 1.

Each finding prints `SL-030 PATH: MESSAGE`. A complete scan ends with `REAL_SURFACE_RESULT files=N findings=M` and returns 0 for a clean scan or 1 for findings. Earlier findings remain visible after failure. Malformed, truncated or unordered output, inconsistent counts, a failed process or a 300-second timeout suppress the summary and return 1. The candidate's stderr passes through.

Literal CR and LF inside a name or diagnostic print as `\r` and `\n` so a finding always occupies one line. The candidate read and wait deadline does not bound writes to a blocked output destination.

Verus checks selection, strict UTF-16 order using the previous path, count updates and agreement, and the exit decision. The scanner owns the inventory. The driver trusts path and process observations, JSON decoding and I/O.

## SL-030 candidate scanner

Build the rule author's candidate with `cargo build --release --locked --bin trureturing-judge-surface-engine` in `ci-detect`. Run `target/release/trureturing-judge-surface-engine TREE` with a Git worktree root. The executable contains the candidate's inventory policy and scanner. It needs an external Git executable on PATH. It does not load an installed judge or execute scanned commands.

The index supplies tracked names. The scanner reads the working files in UTF-16 ordinal path order, including unstaged edits. It recognizes UTF-8, UTF-16 and UTF-32 byte order marks and replaces malformed text. Lowercase `.yml` and `.yaml` files under `.github/`, `tools/ci/actions/` and `tools/ci/workflows/` use the workflow parser. Other files there and all of `tools/scripts/workflow/` use the shell parser. Current admission still uses its own snapshot, opacity, impact and strict UTF-8 checks.

Each stdout JSON line contains a `path` and an ordered `messages` array, including empty arrays. A final line gives `files` and `findings`. Exit 0 means enumeration finished, including when there are findings. A caller must validate the final counts and process status before announcing a result. Bad arguments return 64. Operational failures return 1 with a diagnostic on stderr. Earlier rows may already be visible. The scanner refuses `Meta/tools-release.json` in either the index or the worktree before writing any row. The index alone cannot account for packaged files.

Verus checks the production path classification, ordinal comparator and count updates. Git, filesystem reads, decoding, sorting, the text parsers and JSON transport remain trusted Rust or external operations.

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

## Research deposit header check

The `trureturing-research-header-check` archive installs `trureturing-admission`
beside `artifact-hard-line-limit` and `directory-admission-limit`. Keep both
decimal inputs aligned with the SL-003 `ArtifactHardLineLimit` and
`DirectoryFileLimit` in the consumer's pinned admission rules.
The checker reads these files from its own installation.

Run `trureturing-admission header-check FILE...` in the research worktree.
This preflight checks the six-line or seven-line header shape, required keys,
LF line count, worktree membership and the containing directory's visible
`*.lean` entries. Both limits allow equality. For G modules it follows textual
D5 imports in breadth-first order, reporting reachable I and E modules.
Missing imports are skipped. When invalid UTF-8 interrupts the first module
token of a root import that could still name a D5 module, the check refuses
the file without looking up a partial path. A decoded separator or other
character outside the ASCII module alphabet, including U+FFFD, ends the
token. Invalid bytes in a trailing comment or after a declaration cutoff
do not invalidate that import. Earlier completed findings survive a later
read failure. Imported files still require UTF-8 on the lines read. Full
admission checks GID identity and the compiled import graph separately.

Run `trureturing-admission header-check --dirs DIR...` before adding a file.
This counts direct regular files after repository-relative exclusions and
refuses a directory already at the limit. A missing directory has full capacity.
Both modes report findings in input order. Exit 0 means all inputs passed,
1 indicates a refusal and 2 indicates missing arguments or a wrong command.
Research deposit maps a nonzero check to exit 6 before staging.

Run `trureturing-admission header-check --selftest` to exercise `--dirs` in a
temporary Git worktree. It checks Blueprint pairs, a full Library directory,
direct Lean entries, canonical Problems dossiers and an absolute Blueprint
path. Each check prints its first output line. Exit 0 requires all five
expected results, including refusal of the full directory. Failure exits 1.

Verus checks header error priority, LF counting, both capacity comparisons,
the layer decision, selftest exit expectations and batch exit aggregation.
It checks the ASCII module boundary and the decision to follow, skip or
reject given the decoded prefix and the decoder error flag. Line splitting,
UTF-8 decoding, file access, traversal and rendering are tested in Rust
with Git mocked at the process boundary.

## Current Admission

`trureturing-admission check-current --changed-paths-from FILE` runs the current admission pass from the installed platform archive. It also accepts `--scope-base SHA` and `--scoped-reports-from FILE`. For a protected comparison, use `check-delta --protected-base SHA --changed-paths-from FILE` with the same optional scoped report manifest. Rust validates the arguments and runs the scoped checks. On the first request for Scribe facts it uses the packaged nethost library to load the framework from the first executable dotnet on PATH. Supply a trusted .NET 10 installation on an absolute path outside the checked repository. An invalid first installation fails the check. `TRURETURING_SCRIBE_PROJECTION` selects the independently installed Scribe renderer. The package builds Scribe from the exact revision in `admission-source.json`.

The release job builds `admission-materials` for packaging only. It verifies the platform archive of Current Admission [#670](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.131.pr.670) and stages the two FILEMAP readers, five rule inputs and five historical sources at their registered logical paths. It stages the five package locks and TOWER.yaml under `CheckMaterials/tools/` in the same pass. The workflow compares the six staged CheckMaterials files with both the original archive and the installed package on every platform. The Engine lock under RuleBuildInputs has its own member and digest check. The packager still checks the independently published Scripting files. Both installed FILEMAP sources come from the same pinned Scribe checkout used for compilation. The two historical readers from #670 remain reference inputs. The reference directory contains only the six CheckMaterials files and three registered Scripting text files. Engineering and FILEMAP ABI tests load only the freshly built candidate library and apply their fixed assertions to it. The staging command and the old CLI are excluded from the release. Rust tests replay index, tree, link and historical release requests with isolated command fixtures. The workflow also runs the installed Scribe planner and the pinned [snapshot link checker](https://github.com/the-omega-institute/trureturing-harness-ci/pull/473) against their own inputs. Current Admission needs no Tools checkout. The historical ci-check source interface described above has a separate release.

The same Rust binary selects the executable inventory from the pinned Scribe archive, assembles the ordered platform package and checks all ten historical outputs. It reads source readers from the pinned checkout and authenticates both copies of each registered Scripting input. The legacy CLI check precedes required dependency checks. The selected runtime must supply libQuestPdfSkia and libqpdf under its native directory. The packager rejects a file named `runtimes` and excludes other platforms. It publishes through a temporary file in the destination directory. Tests compare the installed member order, bytes, modes and timestamps. Repeated builds on identical inputs in one environment must also agree on the compressed bytes.

The production Verus module verifies runtime selection, inventory membership and failure precedence, executable modes, selected program type and uniqueness, line counting and digest acceptance. Directory enumeration, platform labels, catalog decoding, mapping paths to input bytes, SHA-256 computation, archive I/O and compression remain trusted. The first historical output uses byte line boundaries including CR and CRLF. The other nine count LF bytes.

The installed protected delta test uses `tests/protected-delta.json`. Its 15 entries record SHA-256 digests from published archives verified against the original pins. Each path list contains sorted regular-file names followed by LF. Each project inventory contains sorted rows of mode 100644, SHA-256 and path separated by tabs and terminated by LF. Archive #164 receives the #230 inventory of 54 projects and returns its own 53. The two Inspector cases use the same 143 source hashes and the four registrations pinned at main repository commit `03c07a48`. For the original archive checks and the separate #345 replay, use the workflow at `2a6626c4`.

Verus checks the option mask transition and the required changed-paths option. The command trusts OS argument and process handling, the published managed assemblies and the .NET runtime. The registered repository rules and rendering behavior are exercised by their own tests and by comparing the actual host.

`trureturing-admission check-source --current [--protected-base SHA]` runs the local gate and CI source prerequisite in Rust. Run it from the checkout root with Git on a trusted PATH. The reader takes the current snapshot before validating the optional protected base. It uses the installed materials and native helpers under `managed/` without starting .NET. It writes the rule catalog to stdout and findings to stderr. Exit 0 accepts the source, 1 reports a blocking finding and 2 reports a usage or infrastructure failure.

Run `trureturing-admission capacity-audit` from the checkout root to inspect the staged blobs. This Rust command reads the Git index, batches the objects and runs the installed audit-counts evaluator without starting .NET. Exit 0 accepts the index, 1 prints capacity findings and 2 indicates a usage or infrastructure failure.

A closed pipe on either output stream preserves the check result and output on the other stream. Other errors writing the catalog or diagnostics exit 2.

Current, delta, source and capacity checks use the first executable regular `git` on the caller's trusted PATH. Empty entries are skipped. Relative entries use the child working directory, normally the checkout root. The protected `diff-tree` call runs in the absolute Git directory and retains the original checkout boundary. A program lookup through either directory, including an intermediate link, fails with a permission error. External links are supported. A rejected selection or a launch error ends the search.

A file named `git` in the checkout remains repository data. Before reading the current index, the reader preserves the launch error for a regular checkout file denied execute access. Argument errors still take precedence. Verus checks argument forms, stage order, executable eligibility and the origin decision over directory identities. The caller supplies the checkout root and trusted external tools. Filesystem observations, link traversal, stable paths and mounts through launch, and process execution are trusted.

An aggregate-free host selects released rule build inputs for the protected source prerequisite by declaring `Meta/ReportProducers/source-rule-build-inputs.json` in FILEMAP and supplying `{"schema":"source-rule-build-inputs-v1"}` at that path. The host installs admission through `Meta/current-admission/mise.toml`, whose pinned checksum authenticates the archive. The protected prerequisite requires this profile as a tracked regular file and validates the materials from the running installation.

The installed admission command verifies the compiler inputs listed in `rule-build-materials.json` when the corresponding logical paths are absent from the repository inventory. An inventoried original must have readable snapshot material. Every declared logical path remains a change detector, along with the binding and the admission profile. The protected prerequisite continues to require physical snapshot inputs when the aggregate pin is present or the binding is absent.

For a protected delta on an aggregate-free host, the caller can supply the installed renderer in `TRURETURING_DELTA_SCRIBE_PROJECTION` and the file paths of installed `engineering-project-files.txt` inventories in `TRURETURING_ENGINEERING_PROJECT_FILES`, separated by the platform path separator. Each snapshot selects the inventory whose bytes match its tracked `Meta/ReportProducers/engineering-project-inventory.json` SHA-256. The topology judge reads graph edges from that snapshot's project registrations and compares project contents by SHA-256. An observed path on that side or a Git-tracked path on the opposite side prevents substitution for the physical project. An unavailable registered inventory or malformed row fails admission. The protected delta uses the same registered rule build inputs as the protected source check.

For a historical Tools archive, `protected-delta-inputs` checks the Scribe member list against its registered SHA-256 and looks up each archived project in the authenticated engineering inventory. The production Verus function `historical_project_rows` returns exactly those lookup values in order. A missing project rejects the historical projection. Paths, SHA-256 calculations and native map lookups are inputs to the proof.

The installed `topology-projects` command calls the Verus-checked `use_published_project` decision. JSON decoding, SHA-256, file reads and the inventory supplied by the Git snapshot reader are the trusted inputs to that decision.

When a scoped report is selected on an aggregate-free host, current and delta admission pass the tracked report input declaration, Inspector source registration and compiled runtime profile to the installed Scribe command in `TRURETURING_SCRIBE_CONTENT`. Its `content-check --dependency-sources --snapshot-from -` command authenticates the Inspector module names and bytes. The admission command verifies the path inventory digest and uses `rule_build_input_available` to fill absent modules in the report snapshot. A readable local change supplies its own bytes. An unreadable tracked or changed module fails the check.

Set `TRURETURING_ADMISSION_REPORT_WORKSPACE` to the absolute path of the installed compiled judge runtime that provides `--host-root HOST verify-scoped REPORT ROOTS`. Current and delta admission require this binding for nonempty report manifests, including checkouts retaining a Tools pin. Empty manifests need no verifier. The captured bundle and its dotted roots go directly to the installed runtime. Verus checks the selection against the absolute path flag, regular file flag and execute bits. The host supplies these facts and verifies the release during installation. When Scribe subsequently checks a Blueprint, it can use the three SDK rule files authenticated by the host's managed analyzer registration in its isolated working directory.

From the consumer checkout, `trureturing-admission gate-authority --check` verifies `Golden/gate-authority-roots.toml` directly in the native executable. The command reads each declared entrypoint and its target without starting .NET. A valid catalog returns 0 and the authority digest. A stale root returns 1. Invalid input or options return 2.

The scoped Scribe session resolves the first executable `dotnet` on the caller's trusted PATH. It rejects repository-controlled locations. The application uses Microsoft's `get_hostfxr_path` from the SDK host pack shipped under `managed/`, with that one installation root. Resolution starts when Scribe first receives a request. A failure stays with that session. Scribe's SDK checks keep their separate environment bindings. The release job includes the SDK license and third-party notices alongside the locator.
