# Issue-backed research readouts

Run `trureturing-research-readouts --as-of UTC --issue N` to read a trureturing preregistration issue, all its comment pages and its cited evidence through the authenticated GitHub CLI. Repeat `--issue` to combine units. Without issue numbers the command accepts a JSON snapshot with `issues` and `evidence` arrays on stdin. UTC uses whole seconds with the spelling `YYYY-MM-DDTHH:MM:SSZ`. The command writes one `research-readouts-v1` JSON result on success. A rejected observation exits 2 and writes a named diagnostic to stderr.

The input grammar and output examples are in the [research reading contract](https://github.com/the-omega-institute/trureturing-tools/blob/4c0a1c5da05fe272a5a3c0dbf43a7a912ad2856d/tools/scripts/agent/research_readouts/README.md#terminal-block-and-evidence). The reader compares exact event identities, registration and settlement times, unedited carriers and the cited excerpts. Binary Brier loss, denominators, coverage and the mean of individual scores use rational arithmetic. Missing predictions, missing shape evidence and unresolved outcomes are carried independently.

The production functions in `src/policy.rs` classify measured coordinates and accept a recorded answer for scoring when its settlement time falls on or before the registered deadline. Verus checks these two decisions. JSON and REST observations, timestamp parsing, rational arithmetic and the settlement evidence are external to these proofs. The caller evaluates the cited mathematical claim and its shape.

From this directory run `cargo test --locked`. The CI workflow builds Linux x86-64, Linux ARM64 and macOS ARM64 assets and verifies the production policy with the selected Verus toolchain on Linux x86-64 and macOS ARM64.
