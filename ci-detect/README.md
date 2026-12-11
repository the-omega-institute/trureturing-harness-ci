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

`trureturing-admission check-current --changed-paths-from FILE` runs the current admission pass from the installed platform archive. It also accepts `--scope-base SHA` and `--scoped-reports-from FILE`. For a protected comparison, use `check-delta --protected-base SHA --changed-paths-from FILE` with the same optional scoped report manifest. The native command checks the option pairs, then replaces its process with the pinned managed rules using the original arguments. The consumer supplies the .NET SDK and the repository. `TRURETURING_SCRIBE_PROJECTION` selects the independently installed Scribe renderer. The package builds its managed rules from the exact revision in `admission-source.json`.

Verus checks the option mask transition and the required changed-paths option. The command trusts OS argument and process handling, the published managed assemblies and the .NET runtime. The registered repository rules and rendering behavior are exercised by their own tests and by comparing the actual host.

`trureturing-admission project-test PROJECT [--filter FILTER]` accepts these exact repository-relative paths.

- `tools/tests/StrataLint.TestEvidence.Tests/StrataLint.TestEvidence.Tests.csproj`
- `tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj`
- `tools/tests/StrataLint.Engineering.Tests/StrataLint.Engineering.Tests.csproj`
- `tools/tests/StrataLint.Configuration.Tests/StrataLint.Configuration.Tests.csproj`
- `tools/tests/StrataLint.Runtime.Tests/StrataLint.Runtime.Tests.csproj`
- `tools/tests/StrataLint.FileMap.Tests/StrataLint.FileMap.Tests.csproj`
- `tools/tests/StrataLint.RepositoryFileMap.Tests/StrataLint.RepositoryFileMap.Tests.csproj`
- `tools/tests/StrataLint.RepositoryConfiguration.Tests/StrataLint.RepositoryConfiguration.Tests.csproj`
- `tools/tests/StrataLint.Rules.Tests/StrataLint.Rules.Tests.csproj`
- `tools/tests/StrataLint.Engine.Tests/StrataLint.Engine.Tests.csproj`
- `tools/tests/StrataLint.RepositoryContract.Tests/StrataLint.RepositoryContract.Tests.csproj`
- `tools/tests/StrataLint.HeaderScript.Tests/StrataLint.HeaderScript.Tests.csproj`
- `tools/tests/StrataLint.InstructionContract.Tests/StrataLint.InstructionContract.Tests.csproj`
- `tools/tests/StrataLint.Cache.Tests/StrataLint.Cache.Tests.csproj`
- `tools/tests/StrataLint.Cache.Native.Tests/StrataLint.Cache.Native.Tests.csproj`
- `tools/tests/StrataLint.Cache.Release.Tests/StrataLint.Cache.Release.Tests.csproj`
- `tools/tests/StrataLint.PlaybookScript.Tests/StrataLint.PlaybookScript.Tests.csproj`
- `tools/tests/StrataLint.ScriptTests/StrataLint.ScriptTests.csproj`
- `tools/tests/StrataLint.Tests/StrataLint.Tests.csproj`
- `tools/tests/StrataLint.Lean.Tests/StrataLint.Lean.Tests.csproj`
- `tools/tests/StrataLint.DeclaredTemplate.Tests/StrataLint.DeclaredTemplate.Tests.csproj`
- `tools/tests/StrataLint.CliIntegration.Tests/StrataLint.CliIntegration.Tests.csproj`
- `tools/tests/StrataLint.LeanReportScript.Tests/StrataLint.LeanReportScript.Tests.csproj`
- `tools/tests/StrataLint.WorktreeContract.Tests/StrataLint.WorktreeContract.Tests.csproj`
- `tools/tests/StrataLint.LeanCacheScript.Tests/StrataLint.LeanCacheScript.Tests.csproj`
- `tools/tests/Trureturing.Truth.Tests/Trureturing.Truth.Tests.csproj` (selected by the consumer’s `Meta/truth-test-project/mise.toml` from the published Scribe test archive)
- `tools/tests/StrataLint.Scribe.Tests/StrataLint.Scribe.Tests.csproj` (selected by `Meta/scribe-test-project/mise.toml`)
- `tools/tests/StrataLint.ResourceObservation.Tests/StrataLint.ResourceObservation.Tests.csproj`
- `tools/tests/StrataLint.RepositoryTopology.Tests/StrataLint.RepositoryTopology.Tests.csproj`
- `tools/tests/StrataLint.ReportSupervisor.Tests/StrataLint.ReportSupervisor.Tests.csproj`

The LeanReportScript project exercises the issued report input and pair scripts and the cache contract commands for judge-producer reuse and invocation-local build records.

The CliIntegration project executes the platform's StrataLint apphost beside the selected assembly. Its SDK fixture reads the four SDK configuration files from the consuming checkout and the three analyzer lists from the installed Admission package.

The DeclaredTemplate project reads source and registrations from the consuming checkout. Its Fourier tests prepare the source and Reg mirror with `make lean-report-prepare` and `make lean-report-scoped`. The checkout supplies the corresponding workspace pins and Lean toolchain. Set `FOURIER_BRIDGE_SOURCE_ARTIFACTS` to consume existing native module archives.

The PlaybookScript project exercises the published deposit command in a temporary Git repository using the caller's Makefile, deposit profile and Reg interface. An installed historical Tools checkout supplies its original workflow script.

The Cache release tests discover and run transport cases with the issued cache publication contract. The clean checkout supplies its Makefile, cache registration and Reg installation profile.

The native Cache test uses Elan and the toolchain in the consuming checkout’s `lean-toolchain` file. It builds a two-module Lean library, removes its transient setup files and verifies that Lake reuses the compiled modules.

Cache runs its registered-path checks with the issued Lean key reader. Its three publication suites use the installed Tools checkout when present. In a clean checkout they use the consumer’s cache registration and the pinned test inputs from the Lean runtime and Tools.

InstructionContract inspects instructions and tracked Lean declarations in the caller’s checkout. It reads the batch-deposit script and review template from the installed Tools archive or, after withdrawal, from the two pinned inputs included with Admission.

ReportSupervisor exercises the supervisor, consumer and library in the caller’s scoped-report workspace. Its 13 runner diagnostics cases use the Tools #291 contract with the installed checkout’s observer and dispatch modules. When the checkout withdraws its Tools archive, those six historical test inputs come from the pinned producer source packaged with Admission.

RepositoryTopology validates Make and Bash test scoping, project registration, and the selected consumer’s selftest. On a checkout without an installed Tools archive it uses the Admission verifier and the source inventory pinned by `Meta/admission-selftest/source.json`.

The ResourceObservation suite exercises the resource sampling library in the installed Tools archive. On a host without that installation, it loads the library from the report runtime selected by `Meta/scoped-report-workspace/mise.toml`.

`trureturing-admission header-check FILE...` checks module headers and their line counts using the Engine capacity rules in the same release. Use `--dirs DIR...` for immediate directory occupancy or `--selftest` to run the directory fixtures. Run the command from the checkout containing the modules. The Rust entry reads the capacity declarations shipped with the selected release. It uses Git to locate the worktree and follows D5 imports for generality-G modules. Verus checks the six- or seven-line header decision and both capacity boundaries. Filesystem and Git observations, text decoding and declaration parsing supply the inputs to those decisions.

The ArchitectureTests suite checks the invoking checkout's Git index, working sources, project registry and solution. The installed and prepared selectors both inspect that checkout. After aggregate withdrawal, the source revision in `Meta/admission-selftest/source.json` selects the project and analysis files supplied by Admission. Tracked changes and deletions take precedence over issued sources.

The WorkflowScript project reads the invoking Makefile and workflows. After withdrawal of the Tools archive, Admission supplies its registered script inputs in a temporary checkout and respects live files and tracked deletions. The full historical project has 169 cases, including 23 failing cases on the original hosts.

StrataLint.ScriptTests exercises the calling checkout's scripts. When the Tools archive is absent, Admission supplies 49 registered inputs and honors tracked changes and deletions. The full suite reproduces 85 passing and 8 failing cases on both historical hosts.

The Lean test project reads the caller's checkout using its pinned Lean toolchain, registered test inputs and the installed Lean CLI.

The full StrataLint.Tests project uses the caller's repository and Lean toolchain. The installation supplies its registered Tools inputs, CLI, analyzers, banned-symbol rules and Scribe script allowlist. The full command preserves the test run's exit status and also accepts a VSTest filter.

The RepositoryConfiguration suite reads the invoking checkout’s FILEMAP and domain policy to verify the canonical policy snapshot and the Chronicle and Papers routes.

Run the RepositoryFileMap suite from the consumer repository root to check its registered files, Reg paths and CI manifests.

Run the FileMap suite from the consumer repository root. Its canonical coverage test reads that checkout's `Meta/FILEMAP.toml` and the files it includes.

Producer CI can run its own compiled test project with `trureturing-admission project-test --built-assembly PATH [--filter FILTER]`. The basename must match a listed test assembly. VSTest loads it and its dependencies from the supplied build directory. The installed, owner-specific TRX validator checks the resulting test run.

The package builds the listed projects in Release with locked restore from `admission-source.json`. From the consumer's working directory, the command starts the .NET SDK's VSTest runner on the installed assembly. It passes a supplied filter as one argument. The installed TestEvidence verifier checks the TRX count and requires an executed identity from the selected assembly. Invalid selections, missing installation files and empty test runs exit 2. When set, `TEST_RESULTS_DIRECTORY` retains each invocation's TRX in its own subdirectory. A relative path is resolved in the consumer's working directory. Other projects use the host's legacy test entry.

Verus checks which installed DLL filename the command can select from the project path and option shape. The Admission archive workflow qualifies the public command through a checksum-pinned mise HTTP installation on each of its three platforms. The test compares TRX test identities and outcomes with the observed Tools #226 and #229 runs.

`trureturing-admission solution-project-tests --results-directory DIRECTORY [--filter FILTER] [--candidate-products DIRECTORY]` runs the issued TestEvidence and Engineering xUnit assemblies together via VSTest from the caller's working directory. Supply the existing directory that receives the solution's TRX files. Admission verifies the new result in a private directory, then publishes it directly as `admission-project-tests-*.trx`. Admission preserves VSTest failure status and publishes any TRX VSTest produced on failure.

The installed TestEvidence verifier requires identities from both owners for an unfiltered run. A filtered run can contribute a valid zero-test TRX. The solution caller verifies the combined results and requires a nonempty test run. Verus checks the decision that accepts a zero-test contribution only with a filter and the pinned verifier's exact zero-test response.

When testing a Tools build, pass `--candidate-products` with the directory containing that run's compiled `StrataLint.TestEvidence.dll`, `StrataLint.Engineering.dll`, and `StrataLint.Runtime.dll`. A standard Release build places all three in `tools/StrataLint.TestEvidence/bin/Release/net10.0`. The command runs the issued test assemblies against those three production DLLs in its private directory. Each DLL is required when the option is supplied. The packaged verifier independently checks the evidence.

`trureturing-admission check-source --current [--protected-base SHA]` runs the source prerequisite used by the local gate. Verus checks the accepted argument forms. The managed repository reader validates the protected base and runs the registered source rules with the caller's working directory.

An aggregate-free host selects released rule build inputs for the protected source prerequisite by declaring `Meta/ReportProducers/source-rule-build-inputs.json` in FILEMAP and supplying `{"schema":"source-rule-build-inputs-v1"}` at that path. The host installs admission through `Meta/current-admission/mise.toml`, whose pinned checksum authenticates the archive. The protected prerequisite requires this profile as a tracked regular file and validates the materials from the running installation.

The installed admission command verifies the compiler inputs listed in `rule-build-materials.json` when the corresponding logical paths are absent from the repository inventory. An inventoried original must have readable snapshot material. Every declared logical path remains a change detector, along with the binding and the admission profile. The protected prerequisite continues to require physical snapshot inputs when the aggregate pin is present or the binding is absent.

For a protected delta on an aggregate-free host, the caller can supply the installed renderer in `TRURETURING_DELTA_SCRIBE_PROJECTION` and the file paths of installed `engineering-project-files.txt` inventories in `TRURETURING_ENGINEERING_PROJECT_FILES`, separated by the platform path separator. Each snapshot selects the inventory whose bytes match its tracked `Meta/ReportProducers/engineering-project-inventory.json` SHA-256. The topology judge reads graph edges from that snapshot's project registrations and compares project contents by SHA-256. An observed path on that side or a Git-tracked path on the opposite side prevents substitution for the physical project. An unavailable registered inventory or malformed row fails admission. The protected delta uses the same registered rule build inputs as the protected source check.

The installed `topology-projects` command calls the Verus-checked `use_published_project` decision. JSON decoding, SHA-256, file reads and the inventory supplied by the Git snapshot reader are the trusted inputs to that decision.

When a scoped report is selected on an aggregate-free host, current and delta admission pass the tracked report input declaration, Inspector source registration and compiled runtime profile to the installed Scribe command in `TRURETURING_SCRIBE_CONTENT`. Its `content-check --dependency-sources --snapshot-from -` command authenticates the Inspector module names and bytes. The admission command verifies the path inventory digest and uses `rule_build_input_available` to fill absent modules in the report snapshot. A readable local change supplies its own bytes. An unreadable tracked or changed module fails the check.

Set `TRURETURING_ADMISSION_REPORT_WORKSPACE` to the installed compiled judge runtime that provides `--host-root HOST verify-scoped REPORT ROOTS`. The verifier receives the captured report bundle and the dotted root names selected for this check. When Scribe subsequently checks a Blueprint, it can use the three SDK rule files authenticated by the host's managed analyzer registration in its isolated working directory.

From the consumer checkout, `trureturing-admission gate-authority --check` runs the packaged StrataLint verifier on `Golden/gate-authority-roots.toml`. It reads each declared entrypoint and its target. A valid catalog returns 0 and the authority digest. A stale root returns 1. Invalid input or options return 2.

## Route a semantic manifest

From the host repository root, run `trureturing-admission route path/to/manifest.yaml` or pipe the manifest to `trureturing-admission route -`. The command accepts a flat YAML mapping or JSON object with the keys `theory`, `plane`, `domain`, `module`, `generality`, `selector`, `artifact` and `tag`. JSON values must be strings. The optional `subdomain` is a slash-separated chain for F, B and formal E. Success exits 0 and writes one JSON record with `gid`, `path`, `stratum` and `skeleton`. Usage and refusals exit 2 with a diagnostic on stderr.

The command uses the checkout's `Meta/FILEMAP.toml`, its explicit includes, and `Meta/domains.yaml`. Formal and Blueprint routes project both the Lean file and the Blueprint `.scribe.cs` source into the immediate directory inventory. Git supplies index paths and unignored untracked paths, and the worktree determines which paths are present. Generated Blueprint Markdown takes no slot. If the checkout still has `Meta/tools-release.json`, structural routes require the archive authorized by its SHA-256 pin and its installed members. A retired checkout uses the worktree inventory directly. [Original routing and capacity contract](https://github.com/the-omega-institute/trureturing-tools/blob/2135d2cca4cccfeaee8f9901f84974b74722714e/tools/StrataLint.Engine/Coordinates/Routing.cs)

The workflow verifies the same Rust decisions the command calls. Verus checks theory and generality eligibility, snapshot and archive selection, GID equality after reversing the path, and the directory limit for a new or existing output. Git, filesystem and archive reads, hashing, JSON/YAML/TOML parsing, coordinate construction and JSON rendering are trusted native operations. The workflow binds the limit to the pinned SL-003 enforcement source, runs locked Cargo tests and exercises the extracted release on Linux x64, Linux ARM64 and macOS ARM64. [Admission manifest route workflow](../.github/workflows/admission-route.yml)

Each workflow artifact `trureturing-admission-route-PLATFORM` has a same-named `.tar.gz` and `.json`. The archive contains `trureturing-admission` and `LICENSE` at its root. The JSON records the checked-out commit and tree, archive SHA-256 and executable SHA-256. The standalone archive supplies the `route` command with Git as its external runtime dependency.
