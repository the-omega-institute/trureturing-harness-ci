# Locked contributor restore inputs

The content repository selects `stratalint-restore-inputs.tar.gz` through
`Meta/worktree-allocator/restore/mise.toml` at the requested Git revision.
The [pinned reader](https://github.com/the-omega-institute/trureturing-harness-ci/blob/33c840d78c016a41dc647a9b5a4322b8fd511132/contributor-restore/src/command.rs)
checks that profile against the commit and verifies the installed bytes
before running the locked .NET restore.

Carry the [original archive](https://github.com/the-omega-institute/trureturing-tools/releases/download/stratalint-restore-v0.1.0-alpha.1.pr.223/stratalint-restore-inputs.tar.gz)
unchanged under the same release tag and filename. Its
[source revision](https://github.com/the-omega-institute/trureturing-tools/tree/c4639332001b6d53595511941f7016acf013b176)
provides 52 project and lock file pairs, the solution, test build properties
and the license. The archive is 27,909 bytes, with SHA-256
`515aa4969110b311615b46a545911fb70b09dd1e2034b6fec2590dd4276f8be7`.

Compare the downloaded bytes before changing the host URL. Replay the
[reader test](https://github.com/the-omega-institute/trureturing-harness-ci/blob/33c840d78c016a41dc647a9b5a4322b8fd511132/contributor-restore/tests/locked.py)
with the selected URL to check the 52 project asset files, refusal of
modified inputs, recovery and the claimed worktree receipt.
