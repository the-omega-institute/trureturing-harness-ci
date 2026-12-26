# Research deposit amendment

Run `trureturing-research-amend WORKTREE` after a prose-only correction to an unpublished research deposit. The command needs Git, `date` and the worktree's `make emit` tools. It stages all changes with `git add -A`, so check for unrelated edits first.

A changed Lean file returns 6 before emission. The command runs `make emit` twice and returns 5 if either pass fails. It leaves any edits made by the first pass in the worktree. After two successful passes it stages the changes and amends the local commit without editing its message. Read `AMEND_EXIT` for the Git commit status and `HEAD` for the resulting revision.

Run `cargo test --locked` in this directory. Rust mocks on an isolated PATH check the exact command sequence, output streams, index, commit IDs and worktree files. Tests retry in the same directory after the Lean refusal and either emission failure, including a first pass that writes nothing. A second correction starts from the amended commit.

The command creates emission logs in `/tmp`. Test cleanup checks the device and inode recorded by the mock for each log. The stale-file checks use private fixtures.

Verus verifies the production Lean guard and emission failure decision. [Historical research amendment](https://github.com/the-omega-institute/trureturing/issues/36447#issuecomment-7598037645)
