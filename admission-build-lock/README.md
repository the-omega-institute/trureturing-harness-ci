# Admission build-lock contract

This Unix executable runs the nine methods of LeanBuildLockTests. The
[LeanCacheScript caller](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.LeanCacheScript.Tests/LeanBuildLockScriptTests.cs)
selects eight build cases individually. The class also contains a linked
reader case. Keep the installed Admission selector on its pinned release.

## Run from an isolated installation

Use the pinned Rust toolchain and locked dependencies. Supply an absolute
path to the trusted LeanCacheScript input directory prepared by
[Admission](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/src/project_test.rs#L464-L601).
Use a temporary directory outside any Git checkout. The input contains the
host Makefile, the original tools/scripts/worktree/lean-cache-run.sh and
tools/scripts/worktree/lean-git/git, plus the consumer's optional
.config/mise/conf.d/reg-interface.toml.

~~~sh
cargo build --release --locked -j2
target/release/trureturing-cache-publish-contracts build-lock \
  --repository "$TRURETURING_LEAN_CACHE_SCRIPT_INPUTS" \
  --case test_missing_git_identity_fails_before_producer
target/release/trureturing-cache-publish-contracts build-lock \
  --repository "$TRURETURING_LEAN_CACHE_SCRIPT_INPUTS" \
  --case test_skip_lock_runs_while_another_build_holds_lock_without_releasing_it
target/release/trureturing-cache-publish-contracts build-lock \
  --repository "$TRURETURING_LEAN_CACHE_SCRIPT_INPUTS" \
  --case test_linked_reader_materializes_pinned_sources_with_offline_origin
target/release/trureturing-cache-publish-contracts build-lock \
  --repository "$TRURETURING_LEAN_CACHE_SCRIPT_INPUTS"
~~~

The Rust fixture creates a main checkout, two linked worktrees and a native
producer. Run only against trusted inputs. The fixture does not invoke the
managed suite or the Python runner. The supplied Makefile, launcher and
reader adapter are the subjects of the tests. They retain their own
dependencies, including Python in the original launcher and adapter.

## Discovery and reporting

Omit --case or pass an empty name to run all nine tests in method-name
order. This runs cancellation, failed build, offline reader, all phases,
missing identity, bypass across phases, bypass during contention,
termination and unrelated repositories. Each test gets a fresh fixture.
Stop its assertions at the first failure, run its cleanups and continue
with the next test. A missing test method reports one loader error without
starting a fixture. An invalid name without the test_ prefix is a usage error.

The command reports each status immediately. After the last test it lists
errors before assertion failures and emits one summary. A test can contribute
both a failure and multiple cleanup errors. Any such result makes the entire
run fail. A diagnostic stream error stops further dispatch.

## Offline reader

The [reader fixture](src/reader.rs) initializes separate Git repositories
under .lake/packages/dep in the main checkout and first linked tree. It
commits Dep.lean with value 1, records HEAD, changes the working copy to
value 2 and creates .lake/build/Dep.olean in the donor. The reader has an
unreachable origin. Resolve Git in the original repository and pass that
path as STRATALINT_LEAN_READER_GIT, with GIT_ALLOW_PROTOCOL=file, to the
linked tree's adapter. Run fetch, detached checkout and remote prune from
the reader package. A command error stops this sequence. Read Dep.lean as
strict UTF-8 with universal newlines. Check the exact committed text before
testing that the reader package contains no .lake path.

## Named protocols

The [case names](src/main.rs) use the original caller's spelling. Each
invocation creates new checkouts. The [interactive cases](src/builds.rs)
observe combined stdout and stderr, register cleanup immediately after
each launch and keep the caller's order of operations.

Each interactive read decodes the entire chunk before returning a line.
An incomplete UTF-8 suffix, including the two bytes ED A0 through ED BF,
stays buffered until more bytes arrive or the stream ends. A complete
invalid sequence in the same read fails even after a newline. The failed
build checks the leader status before reading the remaining output.

| Case | Required observations |
| --- | --- |
| All phases | The main checkout, first linked tree and second linked tree run four, two and one phases respectively. Check contention before every reply and acquire the lock after the last exit. |
| Failed build | Start Bash directly with no targets. Reply 23, require exit 23 and an empty output tail, then admit the waiter. |
| Terminated build | Send SIGTERM to the holder's group, require a nonzero leader status and complete the waiter. |
| Cancelled waiter | Terminate only the first waiter's group. Require a nonzero status and continued contention before starting the next waiter. |
| Independent repositories | Initialize a separate repository and require both producers to enter before replying to either. |
| Missing identity | Fail before producer entry outside a Git repository. |
| Bypass during contention | Finish the bypass while the holder still excludes a queued build. |
| Bypass across package phases | The bypass must leave the lock available at entry and before each of four replies. A normal concurrent build must take the lock. |

Termination errors, including ESRCH, fail the test. Only cleanup permits
ESRCH. A contention probe observes a busy lock without identifying its
owner. The protocol checks the sequence of messages and lock observations
and cannot independently establish how long a waiter blocked.

The missing-identity case runs Bash outside any repository. Its Git lookup
fails before lock acquisition. The runner sends the phase reply, drains
combined output and waits for the leader. The first assertion requires a
nonzero status. The next excludes the literal producer marker anywhere in
the output. Early closure of this child's stdin is benign.

The bypass during contention runs Make with D5.Probe in three independent sessions.
The main checkout enters first. The first linked tree enters with
LEAN_SKIP_LOCK=1. The second linked tree must report waiting with
LEAN_SKIP_LOCK=0. Each phase reply writes and flushes a zero line. A
broken pipe here is an error. After the bypass exits successfully, an
exclusive nonblocking lock attempt on the main checkout's shared lock
must encounter contention. After the holder exits successfully, the
waiter must enter and exit successfully. The final probe must acquire the
lock. Every failed check stops the protocol and cleanup runs in reverse
launch order. If a phase flush leaves unsent bytes, closing stdin after
reaping the leader retries those bytes. A failed close contributes one
separate cleanup error, including any chained failures during the close.
Mismatch reports mark separate changes within similar protocol lines.

The [consumer Makefile](https://github.com/the-omega-institute/trureturing/blob/f51d8e916e780ca60d5fd2f03ae3823d01f6108e/Makefile#L325-L332)
requires a compiler profile absent from the synthetic tree. Its first Make
diagnostic fails the initial line assertion. The [earlier consumer](https://github.com/the-omega-institute/trureturing/blob/550f924464951fd07039751fd7753a2cc9fb0b2c/Makefile#L333-L338)
selects the supplied launcher in that tree. That launcher uses Python for
its own descriptor-9 lock. Keep these inputs and outcomes separate. The
runner does not patch the launcher, supply a missing profile or substitute
a different Make target.

Required inputs follow symlinks. A named pipe fails before opening it or
starting Git, even when there is no writer. The optional profile is copied
only if it resolves to a regular file. Path diagnostics preserve undecodable
bytes as surrogate escapes.

Git, Bash and Make start by direct execve in PATH order. A failed attempt can be
followed by a working executable. If all attempts fail, report the first
error other than ENOENT or ENOTDIR, or the last error if all were lookup
misses. An executable format error never starts a fallback shell. Status
127 from a successfully started launcher is an ordinary nonzero status.

Cleanup sends SIGKILL to the session's group even after a wait. A successful kill or
ESRCH proceeds to wait and close any remaining pipes. Every other signal
error remains visible. A denied kill with a live child can leave processes
behind. The caller retains its external hang guard.

After process cleanup, the runner removes its private fixture tree. If
removal encounters a permission denial, it restores owner access on
restricted directories within that tree and retries once. It checks the
root identity, skips symlinks and leaves regular file permissions alone.
An unresolved cleanup error counts separately from the original assertion.

The runner emits test names and results on stderr, leaves stdout
empty and exits 0 for success or 1 for failure or error. Usage errors exit 2.
A failed diagnostic write or flush exits 120. An initial report failure
prevents fixture setup.
Missing option values fail before a later occurrence can replace them.
Option recognition uses raw names, including unambiguous prefixes. Repository
lookup precedes the test banner. Unix access checks and signal names use nix.
The assertion text uses Unicode 16 categories for the pinned runtime's
nonprinting characters.
Native error details identify the failing operation without synthesizing
interpreter stack frames. For isolated comparison, select the unmodified
historical executable at its original installation, then select this binary
again. Neither step changes a host pin.

## Verification and origin

Run the registered admission-build-lock-tests unit. Its Rust tests substitute
Git, the reader adapter, Make, launcher I/O, waits and group signals at their boundaries. The pinned
Verus check in the [workflow](../.github/workflows/admission-build-lock.yml)
verifies the production byte search, assertion priority, group error policy,
option precedence, exec error retention, deferral at the first UTF-8
error given the decoder facts and EOF, exact line comparisons, phase
counts, leader status checks, lock probe decisions, reader assertion priority,
directory recovery eligibility and the aggregate exit decision in
[policy.rs](src/policy.rs). File operations, flock, PATH construction, execve,
Git, session creation, OS signals, stream transport, option name lookup,
Unicode classification, UTF-8 decoding, reporting and clock readings are
outside the proof.

Adapted in Rust from The Omega Institute's [build-lock fixture](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/lib/lean_build_lock_contract.py)
and [case selection](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/bin/trureturing-cache-publish-contracts)
under the [original Apache license](LICENSE). The 11,419-byte fixture has
SHA-256 2948cd57db098b688ea1426e92cbd4d1fb05d9b0743bd6386a13edd6af78a196.
The separate [11,834-byte correction](https://github.com/the-omega-institute/trureturing-tools/blob/506a20ec1a4b78f5d5d2b3f4bf12470c1e2abb59/cache-publish-contracts/lib/lean_build_lock_contract.py)
can accept a refused kill after polling an exited leader and observing a
vanished group. That changes the result and is excluded here.
