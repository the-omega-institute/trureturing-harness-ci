# Research deposit

From the checkout that owns the research worktree profile, run `trureturing-research-deposit WORKTREE MODULE BRANCH TITLE [TRAILER]`. MODULE is relative to the worktree and omits the Lean extension. The worktree, research ledger, frozen membership, renderer corpus and header tools come from the host's independent pins.

The command checks worktree identity, merges origin/dev, generates a scoped Lean report, freezes the module, renders twice, checks the corpus and header, then commits the files and pushes BRANCH. As in the historical command, a corpus failure is reported and the header check decides whether to proceed. Inspect PUSH_EXIT for the push outcome.

The Verus policy proves the worktree, ancestry, frozen-file, emission and header refusal codes. The external Git, Make and mise processes supply their outcomes. Cargo exercises the orchestration in temporary repositories whose origin is a local bare repository. Setting RESEARCH_DEPOSIT_ORIGINAL to the original op-land.sh also compares the eight scenarios with the historical caller.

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
