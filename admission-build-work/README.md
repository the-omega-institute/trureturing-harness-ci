# Invocation-local Lean build work

The [installed LeanReportScript fact](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.LeanReportScript.Tests/LeanInspectorScriptTests.cs#L7-L28) runs this command in the [cache input root](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/src/project_test.rs#L485-L489). It requires zero and retains both streams on failure.

```sh
"$contracts/bin/trureturing-cache-publish-contracts" build-work --repository "$inputs"
```

This command covers only build-work. Use an isolated prefix. The supplied root must contain the trusted [external recorder](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/lean-inspector/build_work.py) at `tools/lean-inspector/build_work.py`. Use a writable private temporary directory and a matching CPython interpreter and shared library. The CLI uses `python3` on PATH. The single direct recorder call uses the CPython library selected by PyO3 at build time. A matching Python development installation is required to link the Rust command. On Debian multiarch installations the linker name can live in the interpreter's config directory.

## What the command decides

The Rust runner constructs 24 private fixtures for nine methods, captures 23 external command results and calls the external recorder's `record` function once. It keeps subtest roots until method cleanup and reports every failed assertion and input error. Only the direct call writes the timing and work records to the caller's stdout. Rust writes the method report to stderr. An unavailable report stream or failed final stream flush returns 120.

| Input | Required evidence |
|---|---|
| One project build plus native activity | Report 6, programs 0 |
| Phase boundaries and batch duration | First timing row has 40,000,000 ns, 23 ns and an explicit unknown value |
| Four executable captions | Project counts 1, package counts 0 |
| One known and one unresolved target | Positive lower bound 1 |
| Eleven malformed activity rows | Exit 2, invalid native activity diagnostic, no work marker and unchanged previous bytes |
| Atomic publication | Report 2, old hard link unchanged, no staging files |
| Repository alias | Resolved repository in the JSON fact |
| Blocked parent, directory destination or missing log | Exit 2, unknown work, no work marker, previous bytes and sentinel intact, no staging files |
| Direct replacement | Old file still present with its previous bytes immediately before the only replacement, then report 0 |

Work and timing documents must be syntactically valid JSON. The runner reads only the asserted fields. It compares the canonical Unix path to the recorder string with UTF-8 and surrogateescape semantics. An undecodable byte, a literal backslash escape and a Unicode replacement character remain distinct.

The final JSON and the hard link cannot show whether the destination briefly disappeared before replacement. A Rust callback observes `Path.replace` synchronously in the direct call, then delegates the actual operation to the original method. The binding is restored before the result is evaluated. The callback examines the actual destination and does not infer a syscall count from names or poll the directory. Run only with trusted inputs. The external recorder executes in the process for this one observation.

## Verification and scope

Set a private absolute `CARGO_TARGET_DIR`. From this project run

```sh
cargo metadata --locked --format-version=1
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked -j2
cargo build --release --locked -j2
```

Verify the production decisions from the repository root with the configured Verus toolchain.

```sh
"$(mise which verus)" --crate-type=lib --no-cheating --no-external-by-default \
  admission-build-work/src/policy.rs -o "$CARGO_TARGET_DIR/work-policy.rlib"
```

Verus proves the status and marker decisions, report counts, durations, reversible encoding of individual escaped bytes, byte comparisons, prior-file requirement, replacement count, residue check, cleanup eligibility and exit rules on supplied observations. The subject, bindings, process execution, path and filesystem observations, JSON extraction, text decoding, stream I/O and scheduling remain runtime boundaries. The Rust tests simulate the command and direct invocation. Measure a private installation against the unchanged recorder separately. Withdraw and reinstall only that private binary for rollback.

[Tools #291](https://github.com/the-omega-institute/trureturing-tools/blob/1a828a8826f45e23ba9029fc40c44534d0a124da/cache-publish-contracts/lib/build_work_contract.py) supplies the [Apache-2.0](LICENSE) assertion contract. The CLI, reporting, process and cleanup code reuse the [independently reviewed producer primitives](https://github.com/the-omega-institute/trureturing-harness-ci/tree/bf29df368d954e958b1aa4f3fe3a8f7488d81031/admission-judge-producer). No managed test, historical driver or selector is needed.

| Read-only input | SHA-256 |
|---|---|
| 0.1.0-alpha.81.pr.439.tgz | `348273d9515856a1d33fc0bc807be88c8e6ff0958be5103549e85494cf828f3f` |
| build_work_contract.py | `7946ff5aaa92c770bfaf08b7b26dcf39727687c09a09ce229f465d541bf8bf95` |
| build_work.py | `af2b12e15bf5b262e24f47c6cb7478964b9550f3c44f05c611e07245047e6886` |
