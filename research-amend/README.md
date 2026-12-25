# Research deposit amendment

Run `trureturing-research-amend WORKTREE` after a prose-only correction to an unpublished research deposit. A changed Lean file returns 6 before emission. The command runs the worktree's `make emit` twice and stops with 5 if either invocation fails. It then runs the Scribe renderer corpus selected by `Meta/research-renderer-corpus/mise.toml`, stages the changes and amends the existing local commit. The output records the corpus exit status independently of the amendment, following the original research entry point. The worktree needs its existing emit tools, Git and Scribe.

Run `cargo test --locked` in this directory. The tests run the production command with Rust mocks on an isolated PATH. They compare every worktree file after the Lean refusal and each emission failure, verify that nothing was staged or committed, and retry in the same directory. The second emission fails in two cases. One first pass writes corrected prose and the other leaves the original file intact. Both results must survive the failure.

The renderer requires the worktree profile and a nonblank Scribe version. A missing profile, failed version lookup or blank version reports a diagnostic and `SCRIBE_TEST_EXIT=1` without starting the renderer. After a non-blocking renderer failure, the next correction starts from the amended commit in the same directory. The tests compare the index, file contents and simulated commit IDs. No real Git repository is used.

The command creates stage logs in `/tmp`. Test cleanup checks the device and inode recorded by the mock for each log. The stale-file checks use private fixtures.

The production Lean guard, emission decision and renderer selection are also compiled by Verus. [Historical research amendment](https://github.com/the-omega-institute/trureturing/issues/36447#issuecomment-7598037645)
