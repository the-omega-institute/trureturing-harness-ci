# Research deposit

From the checkout that owns the research worktree profile, run `trureturing-research-deposit WORKTREE MODULE BRANCH TITLE [TRAILER]`. MODULE is relative to the worktree and omits the Lean extension. The worktree, research ledger, frozen membership, renderer corpus and header tools come from the host's independent pins.

The command checks worktree identity, merges origin/dev, generates a scoped Lean report, freezes the module, renders twice, checks the corpus and header, then commits the files and pushes BRANCH. As in the historical command, a corpus failure is reported and the header check decides whether to proceed. Inspect PUSH_EXIT for the push outcome.

The Verus policy proves the worktree, ancestry, frozen-file, emission and header refusal codes. The external Git, Make and mise processes supply their outcomes. Cargo exercises the orchestration in temporary repositories whose origin is a local bare repository. Setting RESEARCH_DEPOSIT_ORIGINAL to the original op-land.sh also compares the eight scenarios with the historical caller.
