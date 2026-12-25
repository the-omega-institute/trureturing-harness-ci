# Build the architecture test and TRX verifier

Use Git, the Rust toolchain pinned in this directory and .NET SDK 10.0.103
on Linux or macOS. Put that SDK first on `PATH`. NuGet needs access to its
packages and audit feed. From this directory run

```sh
cargo run --release --locked --bin build-architecture-assemblies -- \
  /path/to/tools-226.pack /path/to/empty-or-new-directory
```

The command installs the complete tree on success and returns zero. A wrong
pack, source digest, SDK, failed locked build or occupied destination causes
a nonzero exit. The build uses a private bare Git repository and a temporary
source directory. It requires neither a Tools checkout nor the #459 release.

## Source boundary

The [#459 producer](https://github.com/the-omega-institute/trureturing-harness-ci/blob/3d7d751d86afb9995e84f73b1c75ea5997af6c8d/ci-detect/admission-source.json)
pins `372fa6de8bc85967fceddb2be5e3226894c80fa1`. Its architecture project
references the verifier and reaches 16 projects including itself. Use
[CI's #896 tools-226.pack](../solution-source/README.md#locked-builds-with-yamldotnet-1812)
from `solution-source-v0.1.0-alpha.3.pr.896`. The builder verifies SHA-256
`cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef`
before indexing the pack and selects commit
`9f4354443e8c3688fbbcc0266b1744ca8f4c9030`.

[inputs.txt](inputs.txt) selects the project directories, build settings,
analyzer inputs, embedded resources, copy items and licenses.
[inputs.patch](inputs.patch) restores the #459 versions of 54 C# files
(47 edits and seven additions, including nine architecture files in total)
and the CLI and Scribe project files. It contains zero-context Git hunks
with full blob IDs. The project references reach the same 16 roots in both
snapshots. All 329 C# files and all 16 project files match #459 after patching.

Keep the #896 central version table and locked packages. Seven locks are
identical. In the other nine the only changes are YamlDotNet version
references from 16.3.0 to 18.1.2 and its NuGet content hash. The build
enables auditing of direct and transitive packages at the low threshold
and retains the source's warnings-as-errors policy.

Before running the SDK, the builder checks all 382 reconstructed files
against SHA-256 `8f86da349b9d1a13768aea69e4bd99b679920f765dbb6f23fe25f1669a2c5241`.
To reproduce this digest independently, select the same paths from #459,
substitute only the #896 version table and locks, and sort relative paths
by byte value. Hash the concatenation of each slash-separated path, a NUL
byte and the 32 raw SHA-256 bytes of its contents.

## Runtime layout and comparison

The Release build maps its physical source root to `/trureturing-tools`.
The two SDK dependency manifests select the DLLs for each consumer.

- `project-tests/assemblies/` contains the architecture DLL, its dependency
  and runtime configuration files, the VSTest 18.0.1 host and dependencies,
  and the xUnit 3.1.4 adapter supplied as a separate build item.
- `managed/` contains `StrataLint.TestEvidence.dll`, its runtime configuration,
  `StrataLint.Engineering.dll` and `StrataLint.Runtime.dll`. As in #459, the
  verifier loads its neighbors directly. The test host has its own copies.
- `LICENSE` and `LICENSE.KaTeX` retain the Apache 2.0 and embedded KaTeX notices.

Compare the [50 output paths](assemblies.txt) and their file hashes across
two builds in different directories. For an independent reference, build
the full #459 source with just the lock repair above and the same SDK and
flags. Compare each runtime file with the corresponding build output.
The historical archive is a layout and behavior reference. Its verifier
PDB records compiler 5.9.0 and runtime 10.0.16, while SDK 10.0.103 uses
compiler 5.0.0 and runtime 10.0.3. The architecture dependency manifest
also changes for YamlDotNet. Byte equality with #459 is not expected.
