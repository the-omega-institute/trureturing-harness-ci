# Admission compiler proofs

The [host Make entry](https://github.com/the-omega-institute/trureturing/blob/9395334894e94fc49857c1d436fb0bc4f9e4eaa5/Makefile#L233-L236)
uses `trureturing-admission compile-proof capability-proof` and
`trureturing-admission compile-proof banned-api-proof` from the same installation.
This binary implements those two calls only. Keep all other profiles independent.

## Build inputs

Run the [compiler proof workflow](../.github/workflows/compile-proof.yml)
from this checkout. The Rust packager takes the pinned
[solution-source #896](../solution-source/README.md#locked-builds-with-yamldotnet-1812)
`tools-226.pack`, [restore #923](../restore-inputs/README.md#yamldotnet-1812)
`stratalint-restore-inputs.tar.gz` and a fresh output archive path. Both assets
are issued by Harness CI. SHA-256 verification precedes extraction. A missing
or damaged asset stops packaging. No historical CLI or Tools checkout is used.

The selected shallow commit is `9f4354443e8c3688fbbcc0266b1744ca8f4c9030`.
The package extracts the Apache license, the two original proof projects
and sources, the analyzer lock, three symbol lists, SDK and build settings,
and Engine with its three project dependencies. The four projects and locks
must match the restore archive byte for byte. The negative fixtures are
outside that solution. The SDK rebuilds the real Engine with locked restore,
NuGet auditing and YamlDotNet 18.1.2. Only its assembly is installed as the
capability fixture's compile-time reference. The archive also contains the
native command, twelve fixture files, license and the [CLR input reader](inputs/Program.cs)
with its runtime configuration and dependency manifest. The SDK builds
this reader under the same pinned settings with a separate empty package
lock. Assemble the archive twice and compare compressed bytes before upload.

## Execution and evidence

Use SDK 10.0.103 and the installed profile at the host root.
Follow [the original selection and diagnostic rules](https://github.com/the-omega-institute/trureturing-harness-ci/blob/cd07cdc4f24aac872d58dbd34a0d99ba8933b07b/ci-detect/src/compile_proof.rs).
Use a complete local proof project in place, including its Engine project for
capability. Otherwise create a temporary project, preferring each available
host file. Replace exactly one registered capability reference with the
installed assembly and use the same locked direct analyzer as the banned
fixture. Never synthesize an API or a compiler result.

After project selection and any fixture projection, launch
`dotnet managed/CompilerInputs.dll` in the selected directory. The CLR
reports its working directory and, for the banned project, reads the
source with `File.ReadAllText`. A NUL separates the UTF-8 directory from
the source. Rust checks the directory against the selected physical path
before using it. The reader makes no proof decision. If the launcher or
reader fails, return its status and both byte streams before attempting
restore. No separate SDK probe runs.

Run locked restore, then the Engine prerequisite for a full capability
project, then the negative build with dependencies and restore disabled.
Each SDK invocation has a 300-second deadline and 16 MiB per output stream.
Append stdout before stderr for each completed step. A launch failure,
overflow or timeout retains those steps and omits the incomplete step.
On timeout, sample the byte counts, observed EOFs and child exit state
before cleanup. Event numbers reflect observation order. The native poll
loop reports its own states and has no CLR tasks or cancellation token.
A projected fixture copies host overrides before launching the CLR. A
single in-process worker performs these copies in order. A blocked open
does not prevent the caller from removing its scratch directory and
terminating by signal. The CLI leaves inherited ignored dispositions for
HUP, INT and TERM untouched. For the other signals in this set, output
writes use default termination once cleanup finishes. A success record follows the completed transcript
only if no interruption is pending.

On interruption, forward the signal to the SDK process group, stop any
remaining group members and wait for the direct child before propagating
the signal. Orphaned descendants need a system or parent reaper.

Only the final build supplies diagnostics. The success record requires exit 1 from that compiler, only the
expected errors and either CS7036 naming metaClear or RS0030 for precisely
the nonempty set of marked rows. A match returns 0, a failed proof returns 1
and infrastructure or usage errors return 2. Restore the entire previous
profile to roll back. There is no fallback to another installation.

[Production Verus functions](src/policy.rs) check byte equality, project
selection, step status, row equality and the final conjunction. Trust the
pinned inputs, SHA-256, archive and filesystem operations, process handling,
text and XML decoding, regular expressions, sorting, CLR, compiler and
analyzer. Rust tests use a command double for the SDK. Real compiler
qualification and release adoption require separate evidence.
