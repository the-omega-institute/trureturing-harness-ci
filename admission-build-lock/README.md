# Admission build-lock contract

This Unix executable runs one selected case for the
[LeanCacheScript caller](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.LeanCacheScript.Tests/LeanBuildLockScriptTests.cs).
Keep the installed Admission selector on its pinned release. The other seven
named cases, the offline reader and whole-suite discovery are outside this
slice. An unsupported selection fails without dispatching another runner.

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
~~~

The Rust fixture creates a main checkout, two linked worktrees, a native
producer and a directory without Git identity. It executes Git and Bash.
The supplied launcher is the subject of the contract. With these inputs its
Git lookup fails before lock acquisition, the reader or a producer can run.
There is no Tools install, managed test runner, interpreter dependency for
the Rust command, archive builder or fallback. Other launcher paths may
have their own dependencies. Run only against trusted inputs.

Required inputs follow symlinks. A named pipe fails before opening it or
starting Git, even when there is no writer. The optional profile is copied
only if it resolves to a regular file. Path diagnostics preserve undecodable
bytes as surrogate escapes.

Git and Bash start by direct execve in PATH order. A failed attempt can be
followed by a working executable. If all attempts fail, report the first
error other than ENOENT or ENOTDIR, or the last error if all were lookup
misses. An executable format error never starts a fallback shell. Status
127 from a successfully started launcher is an ordinary nonzero status.

The command sends the original phase reply, drains combined output and
waits for the leader. The first assertion requires nonzero status. The next
excludes the literal producer marker anywhere in the output. Cleanup sends
SIGKILL to the session's group even after a wait. A successful kill or
ESRCH proceeds to wait and close any remaining pipes. Every other signal
error remains visible. A denied kill with a live child can leave processes
behind. The caller retains its external hang guard.

The selected case emits the test name and result on stderr, leaves stdout
empty and exits 0 for success or 1 for failure or error. Usage errors exit 2.
A failed diagnostic write or flush exits 120. An initial report failure
prevents fixture setup. Early closure of the child's input is independent.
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
Git, launcher I/O, waits and group signals at their boundaries. The pinned
Verus check in the [workflow](../.github/workflows/admission-build-lock.yml)
verifies the production byte search, assertion priority, group error policy,
option precedence, exec error retention and final exit decision in
[policy.rs](src/policy.rs). File operations, PATH construction, execve,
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
