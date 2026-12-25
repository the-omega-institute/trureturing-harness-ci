# Admission cache contracts

Run this producer when building the cache fixture used by
[Admission #439](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/package_admission.py#L66-L81).
It builds one platform-independent input. It does not build Admission, the test
assemblies or the separate Lean runtime.

## Supply the input

Use the pinned Rust toolchain, a C compiler for the locked zlib implementation
and the dependencies in Cargo.lock. With those dependencies cached, run from
this directory using a private output directory.

```sh
cargo build --release --locked --offline -j2
target/release/package-cache-contracts "$RUNNER_TEMP/trureturing-cache-publish-contracts.tar.gz"
```

Pass the resulting path as `--runner-contract` to the
[package step](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/.github/workflows/current-admission.yml#L185-L190)
in place of its download. The executable embeds only the listed source files.
It needs no Git, network, installed Tools, previous release or Python at build
or packaging time. The installed contract still needs Python and each
consumer's runtime inputs.

The command exits 0 silently after replacing the destination with a private
file. Usage errors exit 2. An archive or I/O error exits 1 with a diagnostic
on stderr. Verification precedes staging. Each writer uses a unique temporary
file in the output directory and renames it on success. An interrupted writer
can leave a temporary file, which a retry ignores. To roll back, supply the
original [Tools #291 archive](https://github.com/the-omega-institute/trureturing-tools/releases/tag/cache-publish-contracts-v0.1.0-alpha.8.pr.291)
to the same argument. Restore the generated archive to resume. Both must have
SHA-256 `690cd509b1abc839230cea1c466c5a404c4b8c2e6b84d57b88877a5fbf3b87a2`.

## Sources and installed behavior

The [Apache license](source/LICENSE) and unchanged [bin and lib sources](source)
come from [The Omega Institute, Tools 1a828a88](https://github.com/the-omega-institute/trureturing-tools/tree/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts)
and its [root license](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/LICENSE).
Preserve original fixture data, including the multilingual stderr sample.
The [upstream producer](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/.github/scripts/package-cache-publish-contracts.py)
includes 18 members. Admission authenticates all 18, then omits
`lib/cache_material_contract.py` and installs the rest under
`project-tests/report-supervisor/contracts/`. Only
`bin/trureturing-cache-publish-contracts` is executable.

[Project dispatch](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/src/project_test.rs#L464-L602)
passes this path to [the managed readers](https://github.com/the-omega-institute/trureturing-tools/tree/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests)
via `TRURETURING_CACHE_TEST_CONTRACTS`, except for ReportSupervisor, which uses
`TRURETURING_REPORT_RUNNER_CONTRACTS`.

| Project | Contract arguments in addition to `--repository` |
| --- | --- |
| Cache | `pr`, `snapshot`, `partition` |
| Cache.Release | `release --list`, then `release TransportTests.<name>` |
| LeanCacheScript | `build-lock --case <name>` for eight selected cases |
| LeanReportScript | `build-work`, `judge-producer` |
| ReportSupervisor | `runner-diagnostics --case <name>` for thirteen cases |

When both `Meta/tools-release.json` and `tools/Makefile` exist, Cache.Release
uses the checkout fixture instead. On the aggregate-free path even discovery
imports `lean_cache_release` from the [separate cache inputs](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/cache-project-materials.json)
in the selected repository. An empty directory cannot replace those inputs.

## Verification and the cleanup difference

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked -j2
python3 -IB tests/cleanup.py
verus --crate-type=lib --no-cheating --no-external-by-default src/policy.rs -o target/policy.rlib
```

Verus checks that [the decision used before writing](src/policy.rs) accepts
exactly the pinned digest and returns the supplied bytes on success. SHA-256
computation and binding to those bytes, serialization, compression, filesystem
operations, Python and process behavior remain outside the proof.

[Tools #295](https://github.com/the-omega-institute/trureturing-tools/blob/506a20ec1a4b78f5d5d2b3f4bf12470c1e2abb59/cache-publish-contracts/lib/lean_build_lock_contract.py)
supplies the unchanged [test-only comparison](tests/fixtures/build_lock_295.py)
under the same license. Replacing the 11,419-byte build-lock module with that
11,834-byte file reproduces the
[#295 archive](https://github.com/the-omega-institute/trureturing-tools/releases/tag/cache-publish-contracts-v0.1.0-alpha.9.pr.295).
The digest differs. The producer rejects that archive.

Both fixtures wait and close the pipes after a successful group kill or
a missing group. When the kill is denied, #291 propagates the error.
The correction polls the leader and probes the original group if the
leader exited. Only a missing group allows cleanup to finish. This can
change a verdict. Adopting that fix requires a separate consumer decision.
The tests substitute the child and group signals. They do not establish
which error the Darwin kernel returns on a particular machine.
