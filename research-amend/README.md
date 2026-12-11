# Research deposit amendment

Run `trureturing-research-amend WORKTREE` after a prose-only correction to an unpublished research deposit. A changed Lean file returns 6 before emission. The command runs the worktree's `make emit` twice and stops with 5 if either invocation fails. It then runs the Scribe renderer corpus selected by `Meta/research-renderer-corpus/mise.toml`, stages the changes and amends the existing local commit. The output records the corpus exit status independently of the amendment, following the original research entry point. The worktree needs its existing emit tools, Git and Scribe.

The native comparison exercises both emission failures, a changed Lean file and a successful prose amendment in local Git repositories. The production Lean guard and emission decision are also compiled by Verus. [Historical research amendment](https://github.com/the-omega-institute/trureturing/issues/36447#issuecomment-7598037645)
