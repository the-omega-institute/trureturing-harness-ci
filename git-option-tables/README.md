# Git option table maintenance

Run `trureturing-git-option-tables --repository CHECKOUT` to regenerate the managed SL-030 option tables. Add `--check` to compare the committed C# file and print a unified diff. The generator reads the installed Git's parse-options help and the local git-log manual. A matching checkout exits 0. A discrepancy exits 1. [Original maintenance call](https://github.com/the-omega-institute/trureturing/pull/5492)
