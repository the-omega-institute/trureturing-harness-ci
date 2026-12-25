# Research readouts verification

The research-readouts maintainers own these paths relative to the repository root. Production, tests and the command substitute use Rust. JSON snapshots are synthetic GitHub REST data. All tests run offline with respect to GitHub. Costs per file are unmeasured.

| Path | Input and dependencies | Consumer and operation |
| --- | --- | --- |
| `research-readouts/Cargo.toml` | Rust toolchain and locked dependencies | Cargo builds the reader. Only tests depend on the local GitHub CLI substitute. |
| `research-readouts/Cargo.lock` | Resolved packages and local test dependency | Cargo checks the locked build and test inputs. |
| `research-readouts/tests/command.rs` | Reader executable, `src/policy.rs`, both snapshots and the compiled substitute | Cargo and the installed test executable check exit codes, both streams, exact readings, classification and REST loading. |
| `research-readouts/tests/fixtures/consumer.json` | Issue 1, registration and terminal comments, pull request 101 | Command tests vary the JSON records, carriers, ordering and cutoff before sending a snapshot to stdin. |
| `research-readouts/tests/fixtures/issue-7.json` | Issue 7, two comments and pull request 9 | Command tests compare stdin with the same carriers served over two comment pages. |
| `research-readouts/tests/support/Cargo.toml` | Rust standard library and local sources | Cargo registers the test-only `readouts-gh-fixture` library and its build script. |
| `research-readouts/tests/support/build.rs` | Cargo's `RUSTC`, `TARGET`, `OUT_DIR` and `gh.rs` | The test build compiles the substitute once for the target. Installed tests need no compiler. |
| `research-readouts/tests/support/lib.rs` | Compiled substitute from `OUT_DIR` | The command suite embeds the executable so the archive needs only the reader and suite. |
| `research-readouts/tests/support/gh.rs` | Exact API arguments, empty stdin and private fixture directory | The command suite installs the substitute as the only `gh` on the reader's PATH. It serves the requested REST response or exits with a diagnostic. |
| `research-readouts/tests/section_context.rs` | Source excerpts and theorem identifiers | Cargo checks the reader's section output and diagnostics. |
| `research-readouts/README.md` | CLI and snapshot contract | Researchers run the reader and verify an installation. |
| `.github/workflows/research-readouts.yml` | Cargo targets, production `src/policy.rs` and selected Verus | Research readouts CI builds, tests, verifies the policy on supported runners, packages and runs the installed suite. |

Run `cargo test --locked` in `research-readouts`. The release check runs `./trureturing-research-readouts-test` next to the reader in a writable temporary environment that permits execution. A successful suite exits 0. A failed assertion names the case and returns a nonzero status.
