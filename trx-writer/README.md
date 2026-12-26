# TRX writer

`trx_writer` publishes one TRX 2010 report for an invocation of the native
check-fast or architecture runner. It has no CLI, discovery, inventory, prior
report input, assembly loader or reader dependency.

## Caller contract

1. Export only when `TEST_RESULTS_DIRECTORY` is set and nonempty. Otherwise
   execute and judge the cases directly without starting a writer or creating
   report paths. For export, select the actual cases and create a fresh
   invocation directory in the runner. Propagate selection and enumeration
   errors directly.
   Pass the number of selected **rows**, including each theory case, to
   `Run::start`. Zero and counts above the signed 32-bit limit are rejected.
2. Call `run.execute(|| ...)` once per case in selected order. Inside the
   closure, execute the method and map its returned observation. Pass the
   assembly stem, qualified class, bare method, hyphenated nonzero test ID
   and full display name unchanged. Preserve all theory arguments, quotes
   and whitespace. Distinct IDs may share a method. The writer samples the
   wall clock and monotonic elapsed time around each callback.
3. Map the policy's `Passed` and `Failed { kind, message }` directly. Keep
   the original message for every failure kind, including read and syntax
   failures. Reserve `Error { message }` for an execution reporting a fault
   outside the policy verdict. Supply actual stdout, stderr and stack trace
   when available. Unavailable channels stay empty. The runner retains any
   diagnostics it needs for its own console and exit protocol.
   Pass raw Unicode. In TRX diagnostic text, each UTF-16 unit disallowed
   in XML becomes a lowercase literal escape such as `\u001a`. Each
   supplementary character becomes two escapes, as in `\ud83e\ude84`.
   Tabs, line breaks and existing backslashes survive XML parsing unchanged.
4. Continue after a failed test or reported fault. Propagate writer errors.
   A panic, invalid observation, extra or missing row prevents publication.
   Call `run.finish(&directory)` once. It flushes and syncs a temporary
   file in that directory and persists it as `canonical.trx` without replacing
   existing evidence. On Unix the report uses ordinary file creation
   permissions subject to the caller's umask. Propagate I/O errors to the caller.
5. The runner decides the verdict from its observations. When exporting,
   a successful write returns counts even for failing tests. Check that
   the summary agrees with execution before reporting success. Retain a
   failing report for diagnostics. Recovery uses a new invocation with
   actual execution of the selected cases.

## Explicit Assert.True text and process exceptions

The [worktree checkout fact](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/WorktreeCopyPolicyTests.cs#L8-L14)
supplies decoded Git stdout to `Assert.True`. For that assertion use
`Outcome::Failed { kind: FailureKind::AssertTrueWithMessage, message }`.
Choose the kind from the call that produced the failure. An omitted argument
uses the ordinary assertion diagnostic. Never infer the kind from the text.

Only `AssertTrueWithMessage` accepts an explicitly empty string or whitespace
alone. An empty string omits `Message`. A supplied stack still appears in
`ErrorInfo`. With neither message nor stack, the writer omits `ErrorInfo`
and retains the output streams, or an empty `Output` if both are absent.
Nonempty text keeps all whitespace, including leading and trailing line breaks.

For an ordinary fact that failed with an unhandled process exception, use
`FailureKind::Win32Exception` or `FailureKind::TimeoutException` in
`Outcome::Failed`. Supply the complete nonblank adapter message including
the exception type. The writer adds no prefix. Each of these failures,
including an assertion with empty text, counts as executed and failed.
The runner decides the exit status independently of export.

## Checkout exceptions

For an ordinary fact that throws while reading the checkout, use
`Outcome::Failed` with the complete nonblank adapter message, including
the exception type and ` : ` separator. The writer preserves the supplied
type and text. It does not infer a type from the message or add a prefix.

Use the matching `FailureKind` for `Argument`, `DirectoryNotFound`,
`FileNotFound`, `UnauthorizedAccess`, `Io`, `InvalidOperation`, `InvalidData`,
`DecoderFallback`, `Json` and `KeyNotFound`. Use `TimeoutException` for
`Timeout` and `Win32Exception` for `Process`. For example, a malformed
document read by `JsonDocument.Parse` carries the concrete
`System.Text.Json.JsonReaderException` prefix.

## Worktree copy timeouts

The [copy policy](../architecture-copy-policy/src/git.rs) returns
`Skipped { message }` on a Git timeout. Its [original fact and theory](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/WorktreeCopyPolicyTests.cs#L6-L22)
use ordinary xUnit attributes. The [process helper](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/TestSupport/StrataLint.ProcessTestSupport/TestProcessRunner.cs#L57-L67)
throws `Xunit.SkipException`, which these attributes report as a failed test.
For these cases, map the observed reason to
`Outcome::Failed { kind: FailureKind::SkipException, message }` and retain
the raw reason for the runner. The writer adds `Xunit.SkipException : ` to
the TRX message and encodes the diagnostic once. Supply a stack only if
the execution produced one.

Each such row contributes one to `total`, `executed` and `failed`. The run
summary is `Failed`, even alongside passing rows. A genuine adapter skip
uses `NotExecuted` and follows a different contract. Never infer either
outcome from message text. For these copy cases, count the failure in the
runner as well. A complete run with this failure and no execution fault
returns 1 in both export modes. Decide from the actual observations.

## Report

The same ordered observations populate Results, TestDefinitions and
TestEntries. Each invocation, settings object and execution has a new UUID.
The original test ID survives serialization. Assembly names in storage and
codeBase are logical DLL names. The adapter URI preserves the test identity
convention. No historical installation path, adapter log or stack is invented.
Timestamps use local offsets and seven fractional digits. Elapsed time uses
100 ns ticks. Identity text must be valid XML 1.0. Identifier segments use ASCII
letters, underscores and noninitial digits. Only the outer parentheses of a
theory suffix are structural to this writer.

## Verification boundary

The registered `trx-writer-tests` action runs Rust behavior tests and strict
Verus verification of the production functions in `src/policy.rs`. The
contracts cover identifier and display structure, XML character eligibility,
single-unit diagnostic escaping, the range and reconstruction of surrogate pairs,
nonzero and fresh numeric identities, count limits, execution and completion
predicates, timestamp order, outcome labels, acceptance of blank diagnostics,
message presence and content, text format selection, exception prefixes,
occurrence counts and the all-passed summary. The Rust caller supplies the
failure kind and the result of Unicode whitespace classification.
Selection, execution, provenance of observations, UUID parsing and generation,
platform clocks, hostname, XML rendering and file publication remain outside
the proof. The runner owns the link between each trusted method and its ID.
