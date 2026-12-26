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
NuGet auditing and YamlDotNet 18.1.2. The installed Engine file is the compiler's reference
assembly from `obj/Release/net10.0/ref`. It carries the original signatures
and parameter names for compilation. The executable Engine implementation
and its project dependencies stay in the temporary build tree. A complete
local capability project still builds its own prerequisite.

The package also contains twelve original fixture files, their license,
the Rust driver, a Rust framework resolver, the SDK-generated runtime
configuration for the Engine target, and the SDK's native nethost library
with its license and notices. The packager obtains the host pack version,
platform and SDK path from MSBuild. Assemble the archive twice and compare
compressed bytes before upload. In the same workflow, unpack the release
into a private directory and run both installed commands against an empty
host using direct launch, exec forwarding, missing source and recovery.
Check the compiler records, both streams and the restored installation.
The separate Cargo command suite uses Rust doubles for external commands.

## Execution and evidence

Use SDK 10.0.103 and the installed profile at the host root.
Follow [the original selection and diagnostic rules](https://github.com/the-omega-institute/trureturing-harness-ci/blob/cd07cdc4f24aac872d58dbd34a0d99ba8933b07b/ci-detect/src/compile_proof.rs).
Use a complete local proof project in place, including its Engine project for
capability. Otherwise create a temporary project, preferring each available
host file. Replace exactly one registered capability reference with the
installed assembly and use the same locked direct analyzer as the banned
fixture. Never synthesize an API or a compiler result.

After project selection and projection, invoke the actual `dotnet`
muxer with `--list-runtimes` in the selected directory. Forward a failed
launcher's status and both byte streams. Runtime enumeration alone succeeds
even on an installation with no shared framework. Identify the target from
the native .NET 10 host trace for the direct child's PID. A separate
enumeration started by a forwarder has its own PID. The trace uses a
private temporary directory when available. The initial command search
uses the selected working directory for every empty PATH component,
including an entirely empty PATH. An unset PATH supplies no predicted
identity. The command still performs its own launch. A Linux exec stop
identifies the first successful executable, superseding the PATH
prediction if an earlier candidate had a missing interpreter.

On Linux, account for the launcher's fork and vfork events, including
nested dispatchers within this invocation. A final launcher exec shares
the same request count. Count recipients separately from concurrent
inventory helpers. For a launcher that forks, require exactly one
recipient and enough exit observations to classify every job. Require
the child's successful exit, matching executable, working directory,
both output routes and runtime settings. A non-muxer carrying the intact
request may relay it only as a successful ancestor of the unique recipient.
A tagged sibling, incomplete relay or failed relay blocks admission.
Check the child's PID-specific
trace against the observed root. If no trace is available, require a
host/fxr directory there. A trace alone cannot authorize this path.
An extra argument keyed to the driver PID distinguishes a forwarded
request from a fixed inventory command. The
[pinned .NET 10 parser](https://github.com/dotnet/dotnet/blob/c2435c3e0f46de784341ac3ed62863ce77e117b4/src/runtime/src/native/corehost/fxr/fx_muxer.cpp#L1024-L1061)
ignores a single trailing argument. This checks argument forwarding,
without authenticating arbitrary wrapper behavior.

Restore and build run outside this observation and receive their
original arguments. When exec stops are
unavailable, Linux and macOS can also sample the live child. Check that
the executable path agrees before and after a sample, then bind the
observation to the final installation. Never use stdout to select a
library. Forwarded execs must also match the physical project directory.
Linux reads it at the exec stop or live sample. Darwin uses the direct
child's vnode path and checks argv during the live environment sample.
A different tagged muxer trace can veto a final exec before restore.
A trace alone cannot prove a waiting child's exit status. Darwin does not
supply Linux fork stops. A wait without a confirmed target fails closed.
Clearing the trace can also leave inventory bytes indistinguishable from
caller diagnostics.

A direct muxer inherits the driver's pipes and policy. For a forwarded
muxer compare each of fd 1 and fd 2 with both captured pipes. Remove
inventory from the pipe that actually received it. Route framework,
input and stage failures through the target's observed stderr. Outer
observation parsing and proof verdicts retain the caller's stderr.
Retain only the three
[host roll-forward settings](https://github.com/dotnet/dotnet/blob/c2435c3e0f46de784341ac3ed62863ce77e117b4/src/runtime/src/native/corehost/runtime_config.cpp#L15-L37)
from its initial environment. Linux uses procfs. macOS uses pipe peer
information and KERN_PROCARGS2 when available. Apply observed values or
absence to both resolver calls and the SDK commands. No other child
environment variables are copied back.

If installation, forwarded output route or settings cannot be established,
stop before framework resolution, full-project source reads and restore.
On this rejection path, use the private verbose .NET 10 traces as data
only. Compare the complete set of discovered framework names, versions
and paths with whole inventories on the two pipes. When all probes agree
and their count matches copies on just one compatible pipe, remove the
last copy there. For multiple observed children use the tagged recipients'
individual traces, output pipes and exec-to-exit intervals instead. When
tracing is disabled and successful duplicate requests establish the same
installation, working directory and runtime settings, ask its hostfxr for
one reference inventory without initializing the framework. Require one
complete copy per observed interval, including overlapping intervals on a
shared pipe. Count each complete byte range once. An identical inventory
between requests stays on its original stream along with any surrounding
diagnostics, including non-UTF-8 text.
If the reference resolver fails, retain its actual failure. Remove only
one complete inventory identified by the recipient's own trace and pipe,
inside the observed interval or at the end of the stream without an
interval. Preserve ambiguous copies. A failed launch without a confirmed
successful muxer passes through unchanged.

On Linux a launcher can exit without waiting for its muxer. The captured
pipes can both reach EOF between the muxer's exit stop and its final
wait status. Keep polling that recipient for the terminal status, with
interruption still enabled. Only a normal exit with status zero can
authorize the next step. If the launcher has exited and both pipes have
closed while a job remains unclassified, refuse the proof. Late results
can help account for bytes but cannot authorize compilation.

Keep handling outstanding job notifications for up to one second after
closure. If necessary stop the private launcher group and allow one
more second for exit notifications. Preserve the launcher's status and
captured bytes when cleanup completes. The SDK budgets are separate.
The trace directory lives under a private temporary parent so a late
writer cannot recreate its name as a file after parent removal.

When the waiting launcher fails after its one confirmed muxer succeeds,
retain its status and the bytes following the child's exit on both
pipes. Check the same target inventory and framework even if the launcher
cleared the trace environment. If either resolver invocation fails to start,
report its OS error on the target error stream before the trailing bytes.
Only the first call can retire an inventory from trace evidence. After
the reference list is consumed, a framework error leaves all remaining
bytes intact. A pending caller signal takes precedence over the outer exit.
Complete the inner proof up to its real failure or final compiler result.
As in the
[outer command](https://github.com/the-omega-institute/trureturing-harness-ci/blob/cd07cdc4f24aac872d58dbd34a0d99ba8933b07b/ci-detect/src/compile_proof.rs#L164-L178),
forward a completed observation with `raw_exit`, `transcript`,
`diagnostics` and `source` on the observed output route, then deliver
the launcher's trailing bytes. Do not issue a proof verdict on that
path. JSON escaping can differ between serializers.

Missing, partial or conflicting evidence leaves the streams intact.
They can then include an installation path. Trace data establishes a byte
match only. It cannot identify the writer of an identical replacement.
The identity check can reject a waiting forwarder without Linux fork
events, multiple recipients, a short-lived forwarder, a restricted
process or a non-pipe macOS destination. Live
sampling cannot guarantee observation of every intervening exec.
For a confirmed redirect, keep the entire forwarder prefix and exclude
hidden target output from the transcript. A hidden compiler observation
cannot establish success. These checks concern the captured streams.
They do not reproduce a forwarder's separate output files or arbitrary
changes to the target environment.

On Linux, an absent fd 1 with an accessible descriptor table or a
read-only descriptor cannot receive an observation. Preserve the
forwarder prefix, earlier source failures and the original SDK order.
At observation delivery, use the original CLI output error for the
[Unix write failure](https://github.com/dotnet/dotnet/blob/c2435c3e0f46de784341ac3ed62863ce77e117b4/src/runtime/src/libraries/Common/src/Interop/Unix/Interop.IOErrors.cs#L136-L142).
An inaccessible descriptor table leaves the route unknown.
For Linux's full device, verify the device number on both the observed
descriptor and the local /dev/full handle. A nonempty delivery uses
the actual device write error. Do not reopen a forwarder's arbitrary path.

[The native resolver](src/bin/resolve-framework.rs) uses SDK nethost and
that installation's hostfxr in separate child processes. Obtain one reference
inventory via the native muxer entry point. For a visible muxer remove
one matching suffix of the observed output. At a waiting child's
exec and exit stops, count drained plus queued bytes on its output pipe.
These offsets exclude the launcher's earlier and later writes from the
comparison. When a concurrent writer appends bytes before the exit stop,
accept a unique complete match inside the observed interval and retain
the writer's bytes. An unmatched inventory cannot yield a
proof. Initialize the target framework configuration without running an
application. Forward the host's errors with the native driver's application
path.

For each subsequent SDK command, look for dotnet beside the observed host,
then in the working directory, then in nonempty PATH entries, as in
[Process.Start on Unix](https://github.com/dotnet/dotnet/blob/c2435c3e0f46de784341ac3ed62863ce77e117b4/src/runtime/src/libraries/System.Diagnostics.Process/src/System/Diagnostics/Process.Unix.cs#L706-L750).
Keep forwarder output on infrastructure failure, excluding runtime inventory.
Discard the forwarder's stderr after a completed observation. Unexpected
non-whitespace stdout invalidates that observation.

Rust checks the physical directory and its device and inode across launch.
For the banned proof, [the native reader](src/inputs.rs) opens the original
source before restore, takes a shared lock and decodes UTF-8 or BOM-marked
UTF-16 and UTF-32 with replacement fallback. A blocked read remains
interruptible. Capability proofs do not open a banned source. No launcher
output can provide the source or select a working directory.

Run locked restore, then the Engine prerequisite for a full capability
project, then the negative build with dependencies and restore disabled.
Each SDK invocation has a 300-second deadline and 16 MiB per output stream.
Append stdout before stderr for each completed step. A launch failure,
overflow or timeout retains those steps and omits the incomplete step.
On timeout, sample the byte counts, observed EOFs and child exit state
before cleanup. Event numbers reflect observation order. The native poll
loop reports its own states and has no CLR tasks or cancellation token.
A projected fixture copies host overrides before invoking the muxer. A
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

[Production Verus functions](src/policy.rs) check argument and byte
equality, project selection, admission given output route and settings
availability, pending status given recipient, exit stop and terminal
observations, job completion given uncertainty and exit evidence, refusal
after incomplete closure, early failure given the launch and waiting-child outcomes,
containment of a proposed inventory in a given interval, waiting-child
selection given identity, recipient count, completeness, exit and
stream observations, pipe selection given identity comparisons, path entry
inclusion given the search and emptiness,
output denial given route and payload, prefix length given routing and inventory,
the branches given launcher success and SDK location predicates, byte
order marks, stage status, row equality and the final conjunction.
Execution order, target identification, trace parsing, matching across
intervals, pipe offsets, descriptor and
environment observation and FFI remain outside the proofs. Trust the
pinned inputs, SHA-256, archive and filesystem operations, process handling,
text and XML decoding, regular expressions, sorting, SDK host, compiler and
analyzer. Rust tests use a command double for the SDK. Real compiler
qualification and release adoption require separate evidence.
