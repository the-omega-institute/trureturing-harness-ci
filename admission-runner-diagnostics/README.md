# Runner diagnostics contracts

ReportSupervisor supplies the command and a directory of external subjects.
Run the installed binary from that directory. A nonempty case selects one of
the [13 caller names](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.ReportSupervisor.Tests/RunnerDiagnosticsTests.cs#L7-L34).
Omit the case or pass an empty value to run the suite in method-name order.

```sh
"$TRURETURING_REPORT_RUNNER_CONTRACTS" runner-diagnostics \
  --repository "$TRURETURING_REPORT_RUNNER_INPUTS" \
  --case test_disabled_exec_preserves_pid_argv_and_exit
```

The [input selector](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/src/project_test.rs#L585-L602)
uses an installed checkout or the issued report-supervisor inputs. This
standalone crate serves only runner-diagnostics. Installing it over a shared
contract binary would remove other suites. Keep installations private.

## What the command observes

Rust controls the methods, fault injection, process fixtures and verdicts.
The [original contract](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/lib/runner_diagnostics_contract.py)
has SHA-256 `b6bad8b7dc235f23dff609f005b992279e46e5880816184da83b82a7b6cdbdcd`.
Its Apache-2.0 license is included. No test driver is loaded from that source.

Use trusted subject inputs. The wrapper runs under Python 3 and Rust binds
its module API and the worktree modules with PyO3 in dedicated processes.
Use CPython 3.12 or newer with matching development libraries. The fixed
wrapper is `tools/scripts/report/runner-diagnostics.py`. The external
`tools/scripts/worktree` directory supplies lean_pr_cache, lean_actions,
cache_material, lean_artifact_inventory and lean_cache.

* With observation disabled, compare PID, exact literal arguments, exit and
  empty stderr. With literal true, require records and the business exit.
  A separate process exercises the supplied non-Linux branch.
* Observe the eight memory facts from private cgroup files. Capture dispatch
  inputs for four settings. Replace identity, remote validation, API,
  output and receipt at the call boundary. No workflow is dispatched.
* Exercise startup, permission, missing tool, early exit and cleanup faults.
  Check redaction, incomplete writes, interrupted writes, a closed console,
  stale identities and rollback of a partially started tracer.
* Linux worker cases require real process observations. The worker consents
  only to its wrapper subtree for the direct strace case. The sender is the
  owning Rust process. The worker forwards the fixture cancellation request
  to its own child. PID values read from records are used only for comparisons
  and signal-zero probes. A fresh session bounds group cleanup.
* The fallback case requires a non-dumpable worker, a stopped tracer list,
  worker isolation and completed joins. Linux descendants inherit
  `no_new_privs`. A missing sudo boundary or a set-ID tool fails the case.
  A standard setuid sudo installation cannot establish this result here.
  A boundary double tests observation handling only. Root skips the fallback
  case. Non-Linux systems skip both Linux cases.

Method reports go to stderr. Partial-start observer records use stdout.
Exit 0 means all selected methods passed or were skipped under their platform
conditions. Exit 1 denotes a failure or error, 2 a usage error and 120 a
failed report stream. Removal of the private executable reverses installation.

## Verification

The registered Rust test operation uses process-boundary observations.
Verify the same production predicates in `src/policy.rs` with Verus
`0.2026.04.24.f8e1704`, `--crate-type=lib --no-cheating --no-external-by-default`.
The proof covers decisions on supplied facts. Process identity, scheduling,
decoding, module bindings, filesystem effects, signaling and the external
subjects require runtime evidence.
