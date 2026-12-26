# Cache partition contract

The [Cache caller](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.Cache.Tests/LeanCachePublishTests.cs#L17-L37)
requires a successful exit from one independent command.

~~~sh
trureturing-cache-publish-contracts partition --repository "$inputs"
~~~

Use a private installation prefix. Other independent suites use the same binary name.
This project does not select tests in the host or change the issued archive.

## Inputs and effects

Supply a trusted cache checkout with `Meta/ci-cache-paths.json` and
`tools/scripts/worktree`. The [selector](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/src/project_test.rs#L518-L559)
can supply the original checkout or link the installed tools into a temporary
checkout and copy the registration. The caller chooses the layout.

Use Bash and a `python3` matching the CPython installation used to build the
binary. The supplied cache programs execute with the caller's environment.
Use private writable locations for `TMPDIR` and any `GITHUB_OUTPUT` file.
The keys CLI appends to that file. Imports may write bytecode beside the
supplied modules. No real workflow or remote cache is needed.

Rust builds a fresh repository for each of the five
[partition methods](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/lib/lean_input_contract.py)
using the [shared fixture inputs](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/lib/lean_seed_support.py#L26-L51).
In order, a successful run observes

1. Seven `lean_actions.py keys` calls. Compare Elan and layer identities,
   the release prefix and the six asserted write decisions. The upgraded
   row requires the save field but does not constrain its value.
2. Three `actions_keys` results with controlled system and machine names.
   Check the partition, release prefix and both layer prefixes and keys.
3. Seven `actions_keys` results for one validated manual source and six
   defects. Check both dependency and project save permissions.
4. Four `lean-cache-input.sh partition` rejections requiring exit 2 and empty stdout.
5. Three partition reads across metadata changes and a resolved revision change.

The external function exposes both write decisions. Rust calls it directly
via PyO3, scopes environment and platform overrides to the call and reads
fields in assertion order. The external tools supply observations. All
fixtures, comparisons, subtests, reports and cleanup belong to Rust.

Each platform has its own subtest, including its assertions. For a manual
source defect, only the call runs inside the subtest. A raised call records
an error and leaves the previous keys in scope. Reading and checking the
two permissions happens at method scope in dependency then project order.
A missing field or failed assertion stops this method immediately. The
remaining methods still run after cleanup.

The report goes to stderr. Success returns 0, a failure or error returns 1,
invalid invocation returns 2 and a report write failure returns 120. A FIFO
is rejected as an invalid registration file before reading. Error text does
not reproduce interpreter stacks. For rollback, withdraw only the private
executable and restore the same tested bytes before replay.

## Verification

Use the pinned Rust toolchain, CPython with its link library, cached locked
dependencies and a private `CARGO_TARGET_DIR`. In this directory run

~~~sh
cargo metadata --locked --offline --format-version=1
cargo fmt --check
cargo clippy --locked --offline --all-targets --all-features -- -D warnings
cargo test --locked --offline -j2
cargo build --release --locked --offline -j2
"$verus" --crate-type=lib --no-cheating --no-external-by-default src/policy.rs -o "$CARGO_TARGET_DIR/partition.rlib"
~~~

Check both directory fields in metadata before building. The registered
`test.admission-partition` runs Rust tests using doubles at command and
module boundaries. Exercise the installed command separately with the
actual supplied inputs. The CLI, process and temporary-directory handling
reuse the [build-work implementation](https://github.com/the-omega-institute/trureturing-harness-ci/tree/42fadca10ba764d76da6a9f4500a37e3b2db9bab/admission-build-work).
See [LICENSE](LICENSE).

Verus checks the production predicates in `src/policy.rs` for status,
revision, byte comparisons, write permissions, key relationships and
reporting decisions. Construction of expected values, hashing, parsing,
call order, interpreter bindings, filesystem effects and the behavior of
the supplied programs require runtime validation.
