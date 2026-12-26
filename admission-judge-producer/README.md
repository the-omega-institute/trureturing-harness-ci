# Lean producer reuse contract

The installed [LeanReportScript caller](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.LeanReportScript.Tests/LeanInspectorScriptTests.cs#L10-L28) runs the following suite in its cache input directory on Unix. It requires exit zero and includes both streams on failure.

```sh
"$contracts/bin/trureturing-cache-publish-contracts" judge-producer --repository "$inputs"
```

Supply an absolute path to a directory containing the [external Bash probe](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/scripts/workflow/judge-lean-producer.sh) at `tools/scripts/workflow/judge-lean-producer.sh`. Use a private writable temporary directory suitable for a PATH entry and a PATH containing Bash. The runner creates bundles with spaces in their names. Each complete or partial bundle has its own Rust dotnet double linked to the installed executable. The double records arguments and supplies the expected host diagnostic and status. The suite requires no real assembly, managed runtime or Python driver.

## Decisions

Six methods run in discovery order. The four fallback subtests have distinct temporary roots and share the method's cleanup boundary.

| Observation | Required result |
|---|---|
| Absent directory | Exit 0, empty stdout, exact bundle-absent line on stderr |
| Host exits 2 with the wrong message | Exit 0, empty stdout, stderr contains the bundle-not-runnable fallback |
| No bundle argument | Exit 2 |
| Missing DLL, dependencies or runtime config, then host failure | Each exits 0, stdout is empty, stderr contains the general fallback marker |
| Recorded probe arguments | Exit 0 and one line containing exactly the resolved DLL path |
| Runnable bundle | Exit 0 and exactly the absolute DLL path plus newline on stdout |

The record contains the last probe invocation. It cannot establish how many times the probe ran. A general fallback check does not specify the reason. Preserve these limits when interpreting a pass.

Status precedes stream assertions after text decoding. Only the recorded-arguments check reads the file, and only after exit zero. Failures and errors accumulate separately, with errors reported first. A failed report write or flush stops dispatch after cleanup and returns 120. The suite reports to stderr. Elapsed time, generated paths, assertion layout and interpreter tracebacks are outside the caller's success decision.

## Build and verification

From this project, set an absolute private `CARGO_TARGET_DIR` and run the following commands.

```sh
cargo metadata --locked --format-version 1 --no-deps
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked -j2
cargo build --release --locked -j2
```

From the repository root with the selected Verus toolchain, run

```sh
"$(mise which verus)" --crate-type=lib --no-cheating --no-external-by-default \
  admission-judge-producer/src/policy.rs -o "$CARGO_TARGET_DIR/producer-policy.rlib"
```

Verus checks exact and substring matching, assertion order, single-argument acceptance, aggregate exit, report failure, option classification, execution error retention and directory recovery eligibility. Rust supplies the constants, normalized streams, argument lines, status and filesystem observations. The proof does not cover process execution, the external probe, filesystem races, encoding, or I/O. Rust tests substitute observations at the process boundary. Validate the installed command separately against the fixed external input. Use a fresh private prefix and withdraw only that candidate for rollback. No selector or archive changes are required.

## Source identity

[Tools #291](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/lib/judge_producer_contract.py) supplies the assertion contract under the [Apache-2.0 license](LICENSE). The CLI, reporting, process and cleanup primitives draw on the [build-lock implementation](https://github.com/the-omega-institute/trureturing-harness-ci/tree/e06fe2b1dc03f93f237b48fd081be999ecd1876f/admission-build-lock). The [#439 installation](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/src/project_test.rs#L485-L489) identifies the input and command locations. This executable covers only the judge-producer call.

| Read-only source | SHA-256 |
|---|---|
| 0.1.0-alpha.81.pr.439.tgz | `348273d9515856a1d33fc0bc807be88c8e6ff0958be5103549e85494cf828f3f` |
| trureturing-cache-publish-contracts entry | `8f57d1e39c829521c731d1a7cb846acf8fc906d10ca740afc9e7ce53d871f0ac` |
| judge_producer_contract.py | `a7ab97ef27badf33be5559c737e6c965cd16aa834d0b036d7d6075fbf6069c24` |
| judge-lean-producer.sh | `e745ea4347c17219b1f9da72adbc5c92cb4aed0ada2f8e0053e7c9f14b69ef44` |
