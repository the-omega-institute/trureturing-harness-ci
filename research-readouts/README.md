# Issue-backed research readouts

Run `trureturing-research-readouts --as-of UTC --issue N` to read a trureturing preregistration issue, all its comment pages and its cited evidence through the authenticated GitHub CLI. Repeat `--issue` to combine units. A Make caller may also export its space-separated list as `READOUT_ISSUES`. Without issue numbers the command accepts a JSON snapshot with `issues` and `evidence` arrays on stdin. UTC uses whole seconds with the spelling `YYYY-MM-DDTHH:MM:SSZ`. The command writes one `research-readouts-v1` JSON result on success. A rejected observation exits 2 and writes a named diagnostic to stderr.

## Read a snapshot

From this directory with the installed command on PATH, run

```sh
READOUT_ISSUES='' trureturing-research-readouts --as-of 2026-01-01T04:00:00Z < tests/fixtures/consumer.json
```

The [sample snapshot](tests/fixtures/consumer.json) contains one issue with its comments and one cited pull request. Each carrier supplies `html_url`, `body`, `created_at` and `updated_at`. Include all comment pages as a flat `comments` array for each issue and any additional cited carriers in `evidence`. The reader resolves each citation by URL and checks its excerpt against the body.

An unchanged issue comment registers the event, deadline, binary Brier rule version 1, surprise threshold and predictions in a fenced `research-prereg-v1` JSON block. Each seat reports a model family, the same event and a probability in [0, 1]. Registration time comes from the comment.

An unchanged carrier supplies a fenced `research-terminal-v1` block with the event, execution start, status, settlement time and citations. The reader scores the registered predictions for a `proved` or `refuted` answer settled by the deadline, even if reported later. An `unresolved` or `invalid` record has null settlement time and shape evidence. Without a timely answer, a registered unit must reach its deadline before the reader can report it.

The sample gives probability `"3/4"`, Brier loss `"1/16"` and mode `p2`. The reader uses exact rational arithmetic and compares the mean individual loss with the inclusive threshold. It reports all five counts (`p0`, `p2`, `p5`, `p25`, `p3`), X/Y/Z over measured modes, denominators, coverage and missing counts. Missing predictions leave y and mode null. Missing shape evidence for a timely answer leaves x and mode null. An unsettled unit with predictions has mode `p3` and no scores.

## Verification and review

Verus checks the production functions in [src/policy.rs](src/policy.rs) for mode classification, timely answers and selection of the first marked line in section excerpts. JSON and REST observations, timestamp parsing, rational arithmetic, marker detection and settlement evidence are outside these proofs. The caller evaluates the cited mathematical claim and its shape.

From this directory run `cargo test --locked`. The CI workflow builds Linux x86-64, Linux ARM64 and macOS ARM64 assets and verifies the production policy with the selected Verus toolchain on Linux x86-64 and macOS ARM64.

Use `trureturing-research-readouts section-context SOURCE.md THEOREM` to include a numbered section’s standing assumptions in a theorem review brief. The command returns the original source lines from the heading up to the first following line containing the requested theorem marker. It reports missing input, missing heading and missing theorem with exit codes 2, 3 and 4.

Run `./trureturing-research-readouts-test` beside `trureturing-research-readouts` after unpacking the archive. Use `--list` to see the individual Rust cases and `--exact NAME` to select one. The suite embeds its [fixtures and local GitHub CLI substitute](../.chrono-harness/verification/research-readouts.md). Its live-loader checks require a writable temporary directory that allows execution and run without credentials or network access.
