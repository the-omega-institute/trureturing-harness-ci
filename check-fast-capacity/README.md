# Native check-fast capacity assertions

Iterate over `check_fast_capacity::CASES` and call `case.execute()` once for
each selected row. Start the timer before that call. An observation includes
the assembly, class, method, display name, test ID and a typed outcome.
Theory arguments remain part of the display name. An assertion or command
failure preserves the first error for that case. A fixture or cleanup error
is a failed execution. Continue collecting the remaining cases.

The 21 rows use the original start order from
[the reference suite](https://github.com/the-omega-institute/trureturing-harness-ci/pull/934).
The source contract is `CapacityAuditCommandTests` and the production
command, index reader and repository rules in
[the Tools snapshot](https://github.com/the-omega-institute/trureturing-harness-ci/issues/896)
at `9f4354443e8c3688fbbcc0266b1744ca8f4c9030`. Only test identities are
stored. The library has no managed runtime, report reader or stand-alone
suite command.

## Execution boundary

Eight cases create private repositories. Use an isolated temporary
directory and a trusted Git installation on Linux or macOS. Inherited Git
directory, common directory, worktree, object directory or index overrides
cause fixture setup to fail before the first write through Git. Cases may
remove or shorten their own working files after staging. Enumeration reads
the index, sorts by UTF-16 ordinal path and requests the corresponding
object IDs, including duplicates. A metadata pass precedes body reads.
The body limit includes headers and separators. Check callback assertions
before processing command status, and check each frame before advancing.

`dispatch` accepts the command name as the first argument. It returns
`None` for unrelated commands. The production CLI cases use the same
dispatch, command, index and batch implementations. The two attribution
cases inject index and read errors. The batch protocol cases supply the
original invalid replies directly to the production reader. Registered
unit tests use an in-process index snapshot and start no external program.

## Verification boundary

[Production policy](src/policy.rs) verifies exclusion flags, line counting,
thresholds, stage and header decisions, decimal byte counts, batch splits
and bounds, stream and callback precedence, comparison and status decisions.
File access, process supervision, Git, text conversion, projection into the
checked functions and full diagnostic rendering require separate tests.

The audit and process modules adapt the corresponding private implementations
from [Current Admission](https://github.com/the-omega-institute/trureturing-harness-ci/tree/fe6d5dca9167ff63ce0ba90d377fb6b610392c07/ci-detect/src)
and [the bounded process runner](https://github.com/the-omega-institute/trureturing-harness-ci/tree/1c06920f6717d78e1919a109b8beec82193de72d/ci-detect/src/source_entry).
The diagnostic formatter follows [the native policy assertions](https://github.com/the-omega-institute/trureturing-harness-ci/tree/27e7d965ed1c832c6aeea952c318f129a1406b4a/check-fast-policy/src).
These are source references. Building the library requires no other branch.
