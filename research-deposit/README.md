# Research deposit

From the checkout that owns the research worktree profile, run `trureturing-research-deposit WORKTREE MODULE BRANCH TITLE [TRAILER]`. MODULE is relative to the worktree and omits the Lean extension. The worktree, research ledger, frozen membership and header tools come from the host's independent pins.

The command checks worktree identity, merges origin/dev, generates a scoped Lean report, freezes the module, runs `make emit` twice and checks the header before staging. A failed emission exits with 5. A header refusal exits with 6. After staging, the command commits the files and pushes BRANCH. Inspect `PUSH_EXIT` for the push outcome.

The header check reads the full release version from the target worktree's `Meta/research-header-check/mise.toml`. A scoped `mise ls --current --json http:trureturing-admission` must return one selection from that file. Its requested and resolved versions and the last component of its absolute installation directory must match the pin. The versioned `mise exec` still prepares the environment and can install the release on first use. The command runs `trureturing-admission` by absolute path in the target worktree. A missing program cannot fall back to another installation on `PATH`.

Verus checks exact version agreement given the profile and directory checks, and maps every nonzero header status to deposit exit 6. The operator trusts mise to report the intended installation and prepare its contents. Release syntax, JSON decoding, path checks, filesystem stability and process execution are outside the proof.

The Verus policy proves the worktree, ancestry, frozen-file, emission and header refusal codes. Run `cargo test --locked` in this directory. The tests run the production command with an isolated PATH of Rust mocks and check command order, arguments, both output streams, exit codes and the commit message.

The tests compare the complete worktree file set, index and simulated commits. Each blocking failure is retried in the same directory with the generated files left in place. A rejected push leaves a local commit and no remote research ref. On retry the mock reports no changes to commit (`COMMIT_EXIT=1`) and the command pushes the existing commit. The tests compare the remote ref with the local commit ID. These IDs are synthetic. No real Git repository or remote is used.

The command creates stage logs in `/tmp`. Test cleanup checks the device and inode recorded by the mock for each log. The stale-file checks use private fixtures.

To collect a completed deposit lane, run the following command from the operator's environment.

```sh
trureturing-research-deposit --collect-lane FLIGHT WORKTREE [ATTEMPT]
```

The attempt defaults to 1. Its status, optional result envelope and completion sentinel come from
`consensus-rnd/sshx/FLIGHT/attempt-ATTEMPT` under `TMPDIR` (default `/private/tmp`).
The report also shows the worktree, its changes against `origin/dev`, the local merge check and the matching host PR.
`COLLECT_OK` signals that the collector reached the end of its report. Inspect the recorded lane outcome and diagnostics separately.
Missing arguments exit 64, missing status exits 65, and an invalid worktree exits 66.

The Rust collector reads the optional result directly. No Python interpreter is required.
It preserves the input order of JSON keys and truncates the rendered fields by Unicode
scalar count. A malformed result produces a diagnostic with its path on stderr. The
collector continues with the tree and PR sections even if the result is unreadable.
Verus checks the refusal order, prefix length and the selection of trail or notes.
File I/O, JSON decoding and formatting, UTF-8 iteration and external commands are
outside those proofs.

## Read the status of a research lane

From the operator's checkout, run the command with the repository containing the
research remote and the lane's name.

```sh
trureturing-research-deposit --lane-status "$PWD" "$lane"
```

Set `LANE_WORKTREE` and `LANE_BRANCH` to inspect the paths used for dispatch.
Their defaults are `$HOME/trureturing-op-$lane` and `lane/math/op-$lane`.
The report shows the local commit and clean state, the remote head, and the open
pull request with its ordered checks. A reclaimed checkout still has a remote
and pull request reading.
