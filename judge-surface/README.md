# Candidate admission surface

After building an admission scanner in the candidate checkout, run `trureturing-judge-surface TREE`. The command loads that tree's `tools/StrataLint.Cli/bin/Release/net*/StrataLint.Engine.dll`. With a separately installed candidate Engine use `trureturing-judge-surface TREE --engine PATH/StrataLint.Engine.dll`. Keep the Engine's managed dependencies beside it. The bridge requires the .NET 10 runtime.

The candidate Engine enumerates its inventory, selects the judge surface and scans the working contents of those files. Each finding is printed with its path, followed by `REAL_SURFACE_RESULT files=N findings=M`. A clean scan exits 0, findings exit 1 and an absent candidate Engine exits 64. [Original operator](https://github.com/the-omega-institute/trureturing/pull/5492)
