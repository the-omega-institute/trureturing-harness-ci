# ArchitectureTests source package

The project-test packager can unpack this archive at the root of its
installation. It supplies the four source catalogs and the original bytes
read by the [ArchitectureTests input reader](https://github.com/the-omega-institute/trureturing-harness-ci/blob/3d7d751d86afb9995e84f73b1c75ea5997af6c8d/ci-detect/src/selftest_governance.rs#L461-L507).

| Archive path | Contents |
| --- | --- |
| `selftest-sources/<revision>/inventory.json` | Four inventories identical to the selftest package |
| `selftest-sources/<revision>/architecture.json` | 3,220 logical path to lowercase SHA-256 mappings across four catalogs |
| `architecture-sources/<sha256>` | 833 distinct unmodified file payloads |
| `licenses/architecture-inputs/{LICENSE,NOTICE}` | Source license and attribution |

Use each path once. The installed runtime owns revision selection, historical
authentication, worktree precedence and test execution. Its executable and
managed assemblies are separate inputs to final assembly. This archive
does not install a selftest command or its policy tree.

## Build

Use Git on PATH and the Rust toolchains pinned in each directory.
From the repository root, set `RUNNER_TEMP` to an existing absolute scratch
directory. With the default Cargo target directories, follow the
[package workflow](../.github/workflows/architecture-inputs.yml).

```sh
cd admission-selftest
cargo build --release --locked -j2
target/release/package-selftest "$RUNNER_TEMP/selftest.tar.gz"
cd ../architecture-inputs
cargo fmt --check
cargo test --locked -j2
cargo build --release --locked -j2
target/release/package-architecture-inputs "$RUNNER_TEMP/selftest.tar.gz" "$RUNNER_TEMP/architecture-inputs.tar.gz"
```

Both arguments are archive paths. With a custom `CARGO_TARGET_DIR`, use
its release directory for the binaries. After compilation, packaging is
offline. The builder reads only the four pinned inventory members of the
input archive, without extracting or executing its command. It reads the
two source packs relative to this directory and indexes authenticated
bytes in a temporary bare repository. Exit 0 means the archive was replaced.
The builder then writes the catalog, mapping and payload counts to stdout.
If that stream is closed, the committed package still succeeds. Usage errors
exit 2. Input, Git and archive output errors exit 1 on stderr and leave
the previous archive in place.
Restore the pinned inputs or repair the output directory and rerun the
same command.

## Source and license

The [source revisions and inventory digests](../admission-selftest/sources.json)
identify four [Apache 2.0](../admission-selftest/LICENSE) snapshots of
[trureturing-tools](https://github.com/the-omega-institute/trureturing-tools).
The [catalog pins](catalogs.json) are the entry counts and SHA-256 digests
of the raw `architecture.json` members in the
[Linux x86-64 reference](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/current-admission-v0.1.0-alpha.92.pr.459),
archive SHA-256 `644ac0b98b80ec4fd7e4b1e19b6aa89719db650101247916898360123b1adb34`.
The [source selection](https://github.com/the-omega-institute/trureturing-harness-ci/blob/3d7d751d86afb9995e84f73b1c75ea5997af6c8d/ci-detect/package_admission.py#L27-L63)
covers C# files, project files, the solution and the determinism policy
under `tools/`. The builder archives that subtree alone with empty
worktree attributes. Both the inventory membership and the serialized
catalog must match.

The [governance pack](../admission-selftest/README.md) supplies the commit
and tree identities and 779 selected blobs. `projects.pack` supplies
the other 54. To audit the supplement, index the governance pack in an
empty bare SHA-1 repository. For the four revisions, list the unique
`.csproj` and `tools/StrataLint.sln` object IDs with `git ls-tree -r REV -- tools`.
Keep only missing IDs from `git cat-file --batch-check`. Compare this
sorted set with the blob IDs from `git verify-pack -v` after indexing the
supplement.

The [two CI build packs](../solution-source/README.md#locked-builds-with-yamldotnet-1812)
`tools-226.pack` and `tools-229.pack` from
[the pinned release](https://github.com/the-omega-institute/trureturing-harness-ci/releases/tag/solution-source-v0.1.0-alpha.3.pr.896)
supply 53 of those missing IDs. The remaining
[solution](https://github.com/the-omega-institute/trureturing-tools/blob/3c784afc0b01a3878f4dbefd99b0d274046e3612/tools/StrataLint.sln)
is also in [the preceding snapshot](https://github.com/the-omega-institute/trureturing-tools/blob/b78b393c40d80a0fce072db754db5ed4d3b4269b/tools/StrataLint.sln).
Select its 58,442 bytes by SHA-256
`ab22aa319ba7a67411a21de089071ac370f4726bb8402e6d0ee45a0fb40874ff`
and Git blob ID `5d61cd39882a4829feb542a69eb9be155bf1f081`.
The other two revisions use their own solution blobs. Repack only the
sorted missing IDs with `git pack-objects --stdout --no-reuse-object --no-reuse-delta --threads=1`.
Compression can differ across Git versions.

Verus verifies the [production decisions](src/policy.rs) on parsed inputs.
The expected catalog includes every source and project, the solution
and the determinism policy. The selector matches exact path bytes and
marks a regular member once.
It ignores unrelated selftest entries and architecture directories.
It rejects duplicate or nonregular matches and unexpected architecture
files. The completeness check identifies the first unmarked name.
Verus also checks revision agreement, digest selection and comparison,
catalog counts and payload reuse. Git, pins, parsing, inventory path
formatting, sorting, hashing, serialization and I/O remain trusted.
