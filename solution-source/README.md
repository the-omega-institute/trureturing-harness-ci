# Source packs for contributors

## Standalone solution builds

The [standalone build](https://github.com/the-omega-institute/trureturing/issues/46650)
needs a complete checkout with the SDK configuration, dependency locks,
build scripts and licenses. Use the [locked builds](#locked-builds-with-yamldotnet-1812)
below. The [restore inputs](../restore-inputs/README.md) contain only a
subset of the source tree.

The original snapshots in
[solution-source-v0.1.0-alpha.2.pr.887](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/solution-source-v0.1.0-alpha.2.pr.887)
preserve the YamlDotNet 16.3.0 inputs for historical comparisons.
Each pack contains one commit and its tree, without parent history.

| Input | Default build | Earlier build |
| --- | --- | --- |
| File | `tools-229.pack` | `tools-226.pack` |
| Original tag | `v0.1.1-pr.229.347.gae0a5e284599` | `v0.1.1-pr.226.346.g0a658f91eff9` |
| Commit | `ae0a5e284599a346f13c5322746dcb4fe832145b` | `0a658f91eff9817229c49edb17493205a8c4a109` |
| Root tree | `bbf4ab376de005da89cecf15a452f9fbf34615d9` | `05ce623fca6584bc6213564150c969f41cc8a03f` |
| Bytes | 3,455,065 | 3,474,980 |
| SHA-256 | `11014fc5aec4bfb4cb19617f5c6cff169c164ce14d5d1cc34fcaf6e23ecfd7ae` | `16c33865321a24b952736668ef390e190d3438936d7f4800b4cb384fbf49dfde` |
| Git objects | 1,696 | 1,701 |
| Files | 1,486 | 1,493 |
| Projects | 51 | 52 |

## Locked builds with YamlDotNet 18.1.2

The [locked snapshots](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/solution-source-v0.1.0-alpha.3.pr.896)
in `solution-source-v0.1.0-alpha.3.pr.896` update `Directory.Packages.props`
and the locks that reference YamlDotNet. Each commit has the corresponding
original commit above as its parent. The pack contains the new commit and
its complete tree.

| Input | Earlier build (#226) | Default build (#229) |
| --- | --- | --- |
| Asset | `tools-226.pack` | `tools-229.pack` |
| Commit | `9f4354443e8c3688fbbcc0266b1744ca8f4c9030` | `f0da65d79f644e9d8845264b2d50181e180fd348` |
| SHA-256 | `cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef` | `a875ca4418207de3da7f3b2a34ba6f69ff07dce6e42d670878438f19543fd7d6` |
| Updated locks | 36 | 35 |

Verify the digest before indexing the pack in an empty bare repository.
Mark the selected commit as the shallow boundary. For a standalone build,
tag that commit locally as `solution-226-yamldotnet-18.1.2` or
`solution-229-yamldotnet-18.1.2` and check it out in a new directory.
Confirm HEAD and the full index before running `make -C tools dotnet`.
Keep NuGet auditing enabled and stop on a failed restore.

[Compiler proofs](../compile-proof/README.md),
[restore inputs](../restore-inputs/README.md) and
[check-fast](../admission-check-fast/README.md) all use the locked
`tools-226.pack`. Keep its digest and commit together. The restore packager
reads the solution and project locks. The compiler proofs also need the
Engine sources and the two negative compilation fixtures.

## Compiled dependency inputs

The [contributor command reference](../tools-help/README.md) associates
`compiled-dependencies` and `compiled-dependencies-test` with the host inputs
and [tools-213.pack](https://github.com/the-omega-institute/trureturing-harness-ci/releases/download/solution-source-v0.1.0-alpha.9.pr.914/tools-213.pack).
The pack already contains the dependency reader and its Python fixtures.
The two standalone packs contain a different version of the fixture.

| Dependency input | Value |
| --- | --- |
| Release | `solution-source-v0.1.0-alpha.9.pr.914` |
| Asset | `tools-213.pack`, 3,496,423 bytes, 1,712 objects |
| SHA-256 | `8c68e6d7b89d3fcc8f779e77b164bba516a15b2a90cc8c5643cc834f69e694f6` |
| Shallow commit | `b4a330775e37a79d57610976645c00defd86e5cb` |
| Root tree | `e5faf65a796df927ce0636977c0cc62f2d3289b5` |
| Tools tree | `edd32aa01f46c74ee3b3b8ea24ccad3301456cb6` |
