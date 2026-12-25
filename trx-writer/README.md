# TRX writer

`trx_writer` publishes one TRX 2010 report for an invocation of the native
check-fast or architecture runner. It has no CLI, discovery, inventory, prior
report input, assembly loader or reader dependency.

## Caller contract

1. Resolve inputs, select the actual cases and create a fresh invocation
   directory in the runner. Propagate selection and enumeration errors directly.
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
   Pass raw Unicode. In TRX diagnostic text only, each supplementary
   character becomes two lowercase UTF-16 escapes, as in \ud83e\ude84.
   Existing backslashes and the original test identity are preserved.
4. Continue after a failed test or reported fault. Propagate writer errors.
   A panic, invalid observation, extra or missing row prevents publication.
   Call `run.finish(&directory)` once. It flushes and syncs a temporary
   file in that directory and persists it as `canonical.trx` without replacing
   existing evidence. On Unix the report uses ordinary file creation
   permissions subject to the caller's umask. Propagate I/O errors to the caller.
5. A successful write returns counts even for failing tests. Only accept a run
   if `summary.is_success()` and the runner's independent evidence checks
   succeed. Retain a failing report for diagnostics. Recovery uses a new
   invocation with actual execution of the selected cases.

The same ordered observations populate Results, TestDefinitions and
TestEntries. Each invocation, settings object and execution has a new UUID.
The original test ID survives serialization. Assembly names in storage and
codeBase are logical DLL names. The adapter URI preserves the test identity
convention. No historical installation path, adapter log or stack is invented.
Timestamps use local offsets and seven fractional digits. Elapsed time uses
100 ns ticks. Text must be valid XML 1.0. Identifier segments use ASCII
letters, underscores and noninitial digits. Only the outer parentheses of a
theory suffix are structural to this writer.

## Verification boundary

The registered `trx-writer-tests` action runs Rust behavior tests and strict
Verus verification of the production functions in `src/policy.rs`. The
contracts cover identifier and display structure, XML character eligibility,
the range and reconstruction of diagnostic surrogate pairs,
nonzero and fresh numeric identities, count limits, execution and completion
predicates, timestamp order, outcome labels, occurrence counts and the
all-passed summary. They assume the inputs supplied by the Rust caller.
Selection, execution, provenance of observations, UUID parsing and generation,
platform clocks, hostname, XML rendering and file publication remain outside
the proof. The runner owns the link between each trusted method and its ID.
