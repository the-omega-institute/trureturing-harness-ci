# Native Cache project

This standalone Unix selector runs the [Native Cache fact](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.Cache.Native.Tests/NativeCacheReuseTests.cs)
for the [documented Make entry](https://github.com/the-omega-institute/trureturing/blob/e6e18d7e1a1abd7cbec084c4791bc4cbacfd6737/Makefile#L243-L254).
It accepts only the exact project below. The shared Admission profile also serves
other projects and cannot be replaced by this package alone.

```sh
project=tools/tests/StrataLint.Cache.Native.Tests/StrataLint.Cache.Native.Tests.csproj
trureturing-admission project-test "$project" --filter "FullyQualifiedName~MissingTransientSetupFiles"
```

Run in the consuming checkout with its `lean-toolchain` and `elan` on PATH.
Omit the filter to run the full project. There is one trait-free fact. Both its display name and fully qualified name are
`StrataLint.Cache.Native.Tests.NativeCacheReuseTests.MissingTransientSetupFilesDoNotInvalidateCompiledModules`.
The single-row filter adapts the [native VSTest parser](https://github.com/the-omega-institute/trureturing-harness-ci/blob/10ed9f0efbbe4f43301e2112a5eaae8c1176ac6c/architecture-project/src/filter.rs)
and its byte and operator predicates. The project has no dependency on the
architecture executable, a managed test host, prepared assemblies or Tools.

For each selected invocation the runner writes two Lean modules in a new
temporary Lake package. It calls `elan run <pin> lake build`, hashes the two
compiled modules, removes exactly the two transient setup files and calls
`elan run <pin> lake build --no-build`. Both commands must succeed and both
original paths must have the same SHA-256 values. The [process contract](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/TestSupport/StrataLint.ScriptProcessTestSupport/EngineeringProcess.cs)
allows 180 seconds per command including pipe drainage, and 1 MiB per stream.
A nonempty `JUDGE_SEED_EVIDENCE` directory receives process observations.

Exit 0 requires a passing execution and reports the original assembly evidence.
Exit 1 reports a failed case, including a missing checkout pin or a failed Lake
command. Invalid input, infrastructure errors, an expired guard and a valid
filter selecting no tests exit 2. The last two produce a `NotExecuted` row and
zero rows respectively. Nonempty `TEST_RESULTS_DIRECTORY` retains one fresh
`invocation.*/canonical.trx` per valid invocation. Otherwise reports are temporary.
TRX uses the logical DLL basename and a stable native test ID. The report does
not refer to a physical managed assembly. Existing reports are never read.

The registered locked Rust tests use an executable double at the elan boundary.
Strict Verus checks the production byte and filter predicates, exact argument
shape, counts for deletion, paired digest comparison and result classification.
The parser, process and file observations, hash computation, artifact pairing,
ordering, TRX I/O and actual behavior of Lean and Lake require separate checks.
