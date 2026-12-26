# Runtime project

This independent Unix installation accepts the [registered Runtime selector](https://github.com/the-omega-institute/trureturing/blob/9962824a0d73b0273f8be664843f74a896247458/Meta/engineering-projects.json#L1177-L1198)
through the [host Make entry](https://github.com/the-omega-institute/trureturing/blob/9962824a0d73b0273f8be664843f74a896247458/Makefile#L244-L254).
Use a private checksum-pinned profile for this package. Keep the ordinary
Admission profile for other projects.

```sh
make test-project TEST_PROJECT=tools/tests/StrataLint.Runtime.Tests/StrataLint.Runtime.Tests.csproj
```

`TEST_FILTER` selects methods by fully qualified name or individual rows
by display name. `TEST_RESULTS_DIRECTORY` retains one invocation directory
per call. The 35 [source cases](https://github.com/the-omega-institute/trureturing-tools/tree/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.Runtime.Tests)
cover 22 methods. The evidence line counts distinct executed methods.
The CLI returns 0 for complete success, 1 for failed assertions and 2 for
bad selection, missing evidence, reporting errors or unresolved guards.
A failed assertion takes precedence over an unresolved guard. A diagnostic
write failure leaves the verdict and the other rows intact. Failed delivery
of the acceptance line returns 2 and retains the completed report.
An empty selection writes zero rows. A classified guard retains its
`NotExecuted` row alongside the completed results.

The installed runner owns the child process group and uses concurrent
nonblocking pipes. The command probes require `/bin/sh`, `/usr/bin/head`,
`head` on PATH, `/usr/bin/true` and `/dev/zero`. Startup faults and reader
faults use the same invocation-local seams as the [reference runner](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/StrataLint.Runtime/BoundedProcessRunner.cs).
Timeout snapshots record observations before settlement. The TERM case
allows up to 20 seconds for settlement. Worker teardown has a separate
five-second drain deadline. Caller cancellation retains priority over a
deadline. The ordinary hang guard is five minutes. The Rust implementation
uses native error kinds and task states.

The registered test command supplies Rust peers at the child command
boundary. The production binary always launches the real commands.
The archive contains the binary and the Apache license. It needs no
managed assembly, source checkout or interpreter for project logic.

Strict Verus checks selection, filter operations, overflow-safe limits,
startup tagging, interruption precedence, completion requirements and
verdicts over supplied observations. Process scheduling, signal delivery,
pipe I/O, identity checks, filter parsing and TRX serialization remain
outside those proofs.
