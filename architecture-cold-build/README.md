# Cold-build architecture assertions

Call `Case::execute_typed(Inputs)` once inside each
selected method's timing interval. `CASES` follows the two start times in the
[fixed ArchitectureTests invocation](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459).
The result has assembly, class name, method name, display name, full test ID
and one typed outcome. The caller owns selection, timing and optional reports.

`TypedObservation` preserves all five identity fields. For
`TypedOutcome::Standard(outcome)`, use the existing `Outcome` mapping.
For `TypedOutcome::DecoderFallback { message }`, record an executed failure
and pass the complete message unchanged to the writer's `DecoderFallback`.
The message includes `System.Text.DecoderFallbackException : ` exactly once.
The compatibility entry point `Case::execute` keeps its original
`InvalidOperation` classification for this diagnostic.

## Production inputs

For `Case::Budget`, supply `lean_assembly` from the
[issued Lean runtime](https://github.com/the-omega-institute/trureturing-harness-lean/releases/tag/compiled-judge-runtime-v0.1.0-alpha.66.pr.839.from.451).
Use the unmodified `managed/StrataLint.Lean.dll` member for Linux x86-64,
Linux AArch64 or macOS AArch64. The [member pins](src/budget.rs) authenticate
the bytes read by the [native reader](../architecture-policy/src/dependencies.rs).
It follows the policy type's field range and each field's own Constant row.
No managed code runs. The runner must supply the member separately.

The [production manifest](https://github.com/the-omega-institute/trureturing-harness-lean/blob/310444e32baa90337cdf8fe900d5c562dd721826/tools/compiled-judge-runtime/managed-inputs.sha256#L129-L135)
binds the [policy](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/StrataLint.Lean/Lean/LeanCacheBudgetPolicy.cs#L40-L47)
and [provisioner](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/StrataLint.Lean/Lean/LeanCacheProvisioner.cs#L69-L99).
The [assertions](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/Runtime/ColdBuildBudgetReviewLineTests.cs#L7-L39)
compare the cutoff before the floor. Checkout edits cannot change an issued
constant. Missing or unauthenticated data returns an execution error.

For `Case::Candidate`, supply the invoking `checkout`, an absolute trusted
`git` executable and a writable temporary directory outside the checkout.
Git configuration must be trusted. The caller's repository and index location
variables are removed from child processes. Configuration selection remains
effective, including global excludes.

1. Initialize an isolated repository and write the original C# call as inert text.
2. Read three fresh projections. Check the declared path, then the single file's
   decoded text, then one finding from the [shared scanner](../architecture-policy/src/scans.rs).
3. Stage the violation, overwrite the file and require no findings in a fourth
   projection. Delete the working file and require an empty fifth projection.
4. Dispose of this invocation's directory, including on failure. A terminal
   cleanup error propagates. The runner does not sweep other runs.

Each projection streams the complete index and separately enumerates untracked
paths. Both commands decode stderr strictly only on a nonzero exit. Invalid UTF-8
raises a decoder failure. Valid text, even an identical translation diagnostic,
keeps its original `InvalidOperation` classification. A blank diagnostic uses
the command's fallback. Earlier stream errors retain priority.

Each Git read has 120 seconds and a 64 MiB diagnostic limit. The untracked
listing also has a 64 MiB stdout bound. This fixture has no release pin,
registered overlays or declared links. Init and add have a 300-second hang guard
and 1 MiB per stream. Their timeout alone returns `Skipped` with the raw
hang-guard reason. The ordinary fact treats that exception as a failure.

A native Git start failure returns `LaunchFailed`. An inventory timeout returns
`InventoryTimeout`. Count both as executed failures. Each message includes its
exception type. Forward it unchanged. The timeout retains the process snapshot
and renders its recorded inner exception when available. An invalid caller
path remains an execution error. A nonzero setup exit fails the numeric
assertion. Other inventory errors retain their diagnostic. The first failed
assertion ends the method. A retry creates a new repository.

## Verification and recovery

The [registered checks](../.chrono-harness/projects.json) run the Rust tests
with mocked external boundaries and verify [production decisions](src/policy.rs)
with strict Verus. These cover exact pin, type and field selection given decoded
inputs, literal flags, budget priority, path prefixes, step transitions, counts,
exit codes, Git fault classification by step and cleanup retry decisions.
The [inventory policy](../ci-detect/src/policy.rs) verifies the exit guard and
selection of a translation error, trimmed text or fallback given the decoder
result. The shared architecture policy supplies
verified ordered and byte comparisons and hang predicates. Trust boundaries
include the issued identities, hash computation, metadata and text decoding,
process and filesystem observations, diagnostic rendering and runner binding.

Repair the input path or restore the pinned member before retrying a failed
budget read. For fixture failures restore a working Git configuration and
scratch directory. To roll back, deselect this component in the caller and
restore its previous locked build. This library ships no assembly or executable.
See [NOTICE](NOTICE) and [LICENSE](LICENSE).
