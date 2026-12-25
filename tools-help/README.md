# Command reference for contributors

Run `make tools-help` at the root of [trureturing][host] to print the
[pinned reference](trureturing-tools-help.txt). Use `make help` for the host
target list. Brackets mark optional arguments. Choose one value where
alternatives are separated by `|`.

## Where to run each command

- **Host.** Run the 14 commands without `-C tools` from the host checkout
  root. Preview cleanup with an explicit `FORCE=0`. An inherited `FORCE=1`
  can make `clean-all` delete files. Only a command-line `FORCE=1` enables
  removal for `clean-lanes`. Its preview can list trees that the removal
  checks protect, including trees with pending source or Git locks.
- **Standalone solution.** Follow the [build instructions][build] for
  `tools-229.pack` or `tools-226.pack`. Run `dotnet`, `capacity-audit` and
  `research-readouts-test` with `make -C tools` from that checkout's root.
  For a different index, give `capacity-audit` an absolute `REPOSITORY` path.
- **Private contributor checkout.** The [full solution instructions][test]
  pair the host inputs with `tools-213.pack`. The full check runs FILEMAP
  before the managed `test` target. Use this prepared checkout for
  `compiled-dependencies` and `compiled-dependencies-test` too.
- **Scribe.** After an intentional renderer change, run
  `make -C tools update-renderer-contract` in [Scribe][scribe] at the
  [pinned tag][renderer]. Review the updated digest with the change.
- **Original experiments.** Run the `xi-quantization` and `prime-slab-*`
  commands from the standalone checkout. For the GPU slab input,
  `EXPERIMENTS_ROOT` defaults to a sibling
  [trureturing-experiments][data] checkout. Supply the CPU input, its
  SHA-256 and the output directory explicitly.

## Release

Publish [the text](trureturing-tools-help.txt) byte for byte as
`trureturing-tools-help`, including the final newline. The [host target][reader]
reads it as plain text. This reference adapts the [original command list][source].
Include the [Apache 2.0 license](LICENSE) with the distribution.

[host]: https://github.com/the-omega-institute/trureturing
[build]: https://github.com/the-omega-institute/trureturing/blob/9f9ebf168fb3566be52f52c4f6e3596a2db8adae/docs/CONTRIBUTING.md#build-the-managed-tools-solution
[test]: https://github.com/the-omega-institute/trureturing/blob/9f9ebf168fb3566be52f52c4f6e3596a2db8adae/docs/CONTRIBUTING.md#test-the-full-managed-solution
[scribe]: https://github.com/the-omega-institute/trureturing-harness-scribe
[renderer]: https://github.com/the-omega-institute/trureturing/blob/9f9ebf168fb3566be52f52c4f6e3596a2db8adae/Meta/scribe-test-project/mise.toml
[data]: https://github.com/the-omega-institute/trureturing-experiments
[reader]: https://github.com/the-omega-institute/trureturing/blob/9f9ebf168fb3566be52f52c4f6e3596a2db8adae/Makefile#L191-L195
[source]: https://github.com/the-omega-institute/trureturing-harness-ci/blob/d980733d4c32e759b9efdc7a41458b4f84ce82a4/tools-help/trureturing-tools-help.txt
