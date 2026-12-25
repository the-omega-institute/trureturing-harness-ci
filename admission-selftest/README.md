# Admission selftest

The host runs `trureturing-admission selftest` from the repository root.
Install the executable alongside `selftest-sources/`. Git must be on PATH.
The host selects one inventory by full commit and SHA-256 in
`Meta/admission-selftest/source.json`. Only paths in the host Git index can
override packaged policy files, project membership or source declarations.
The command reads the host twice and prints the success transcript only
when both observations agree. A disagreement exits 1. Usage, input and
governance errors exit 2 on stderr.

## Historical installations

After reading the index on each pass, the command checks the old pointer
only when both the `tools/` directory and the `Meta/tools-release.json`
file exist. The pointer must have a 64-character lowercase hexadecimal
`sha256`. A development tag `vN.N.N-dev.g<commit>` must carry the full
commit and omit `source_sha`. Other versions require `source_sha`.
Both forms require 40 lowercase hexadecimal digits for the commit.

A malformed pointer or a commit matching the selected inventory exits 2
with empty stdout, even if a valid archive is cached. A different valid
commit or either path alone leaves input selection unchanged. The reader
never opens the old archive or grants priority to untracked files.

Hosts requiring the old installation can stay on release
`0.1.0-alpha.1.pr.928`. To roll back, restore only the host's
`Meta/admission-selftest/mise.toml` for that release, including its platform
checksums. Keep `source.json` unchanged and run `make selftest` again.

## Build

In this directory, with the pinned Rust toolchain and Git, run the same
build and packaging steps as [the workflow](../.github/workflows/admission-selftest.yml).

```sh
cargo fmt --check
cargo test --locked -j2
cargo build --release --locked -j2
target/release/package-selftest "$PWD/trureturing-admission-linux-x86_64.tar.gz"
cargo test --release --locked -j2 --test installed -- --archive "$PWD/trureturing-admission-linux-x86_64.tar.gz"
```

Use the target platform in the filename. With a custom `CARGO_TARGET_DIR`,
use its release directory for both binaries. The packager reads
`governance.pack` in the current directory. It verifies the source digest,
indexes those bytes in a temporary bare repository, rebuilds each inventory
and checks [the four pins](sources.json) before replacing the output.
Only the native command, four inventories and forty policy inputs ship.

## Installed regression

The archive test runs the unpacked release executable against all four pins
in [sources.json](sources.json). It checks the complete [success output](tests/fixtures/pass.txt)
for the small FILEMAP and Carrier fixtures, including the 27 registered rules
and four deferred cases. Only a Rust mock of the Git index is on PATH.
The mock can switch the domain file or introduce a conflicting pointer
between observations. A changed second digest or a rejected second input
must leave stdout empty.

The [namespace fixture](tests/fixtures/namespaces.txt) lists the directory
under `tools/`, expected root namespace and relative global exceptions from
the [54-project host](https://github.com/the-omega-institute/trureturing/blob/a8ae5a8cdd44d337585b0df1b9cb5a1ac9107413/Meta/engineering-projects.json).
The [53-project host](https://github.com/the-omega-institute/trureturing/blob/85857ce8e90e3141aac4f78b7af74303c9209a1c/Meta/engineering-projects.json)
omits PrScript. Both 52-project inventories also omit HeaderScript.
The fixture uses one recursive C# include per directory, test-support roles
and empty references. It tests ownership independently of inventory declarations.
The test compares tracked and untracked policy and namespace changes,
checks a tracked project deletion and exercises both pointer formats.
It verifies the diagnostic on rejection and checks recovery after repair.
No source checkout, historical archive or managed runtime is needed.

## Source and verification boundary

The runtime and inventory rules come from
[the native command](https://github.com/the-omega-institute/trureturing-harness-ci/tree/13ecd64eef2a853f4ed757c2b334cf066fc5226a/ci-detect).
The [original source pins](https://github.com/the-omega-institute/trureturing-harness-ci/blob/13ecd64eef2a853f4ed757c2b334cf066fc5226a/.github/workflows/current-admission.yml#L36-L63)
identify four snapshots of [the source repository](https://github.com/the-omega-institute/trureturing-tools)
under the [Apache 2.0 license](LICENSE). The pack contains unmodified Git
objects. It can be inspected with `git index-pack --stdin` in an empty
bare repository, then `git ls-tree -r REV -- tools` and
`git cat-file blob REV:PATH`. It is a partial object set. For each pinned
commit it includes the commit and root tree, every tree under `tools/`,
all C# source blobs there and the ten policy blobs read by
[the inventory builder](src/selftest_governance.rs). The other project
files contribute names and modes through the trees. No parent traversal
or checkout is needed. The union contains 1,103 distinct objects.
For a source audit, sort the unique object IDs in byte order and compare
them to the object IDs from `git verify-pack -v` on the indexed pack.
Compression may vary with the Git version.

All four trees share the registration and catalog blobs with the
[managed reference](https://github.com/the-omega-institute/trureturing-tools/blob/a9d54b471af91f5dc590987346fc5523ecc4bd3e/tools/StrataLint.Engine/Rules/RepositoryRules.cs#L60-L201).
The packager compares the native descriptor list with the registered
numbers and deferred cases using that fixed source syntax. Any new syntax
requires review. The installed reader still checks policy, XML, locks,
namespace ownership and sorted diagnostics on the selected inputs.

Verus checks the production predicates for FILEMAP bytes and names,
formal routes, transcript equality, namespace membership and governance
decisions. The [conflict predicate](src/policy.rs) rejects exactly when
a parsed historical source is present and its bytes equal the selected
commit. Git, path checks, parsing, hashing, source extraction, filesystem
access, serialization and archive I/O remain outside the proof.
