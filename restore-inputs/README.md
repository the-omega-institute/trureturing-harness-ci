# Locked contributor restore inputs

The [pinned reader](https://github.com/the-omega-institute/trureturing-harness-ci/blob/33c840d78c016a41dc647a9b5a4322b8fd511132/contributor-restore/src/command.rs)
checks `Meta/worktree-allocator/restore/mise.toml` against the selected
commit and verifies the installed archive before running the locked
.NET restore. Select the archive and the YamlDotNet version in the root
`Directory.Packages.props` together. Keep NuGet auditing enabled.

## YamlDotNet 18.1.2

Use [stratalint-restore-v0.1.0-alpha.2.pr.923](https://github.com/the-omega-institute/trureturing-harness-ci/releases/download/stratalint-restore-v0.1.0-alpha.2.pr.923/stratalint-restore-inputs.tar.gz)
with the raw filename `stratalint-restore-inputs.tar.gz`. The archive is
27,910 bytes, with SHA-256
`5140e1a1fb4d1aeb33ef4afef64d96118b6b88869e3637fbcca2e026be3447af`.

### Rebuild the archive

Download [tools-226.pack](https://github.com/the-omega-institute/trureturing-harness-ci/releases/download/solution-source-v0.1.0-alpha.3.pr.896/tools-226.pack)
from [the #896 solution release](../solution-source/README.md#locked-builds-with-yamldotnet-1812).
From this directory, build with Cargo and run the packager offline with Git on `PATH`.

```sh
cargo build --release --locked
target/release/package-restore-inputs /path/to/tools-226.pack target/restore
printf '%s  %s\n' 5140e1a1fb4d1aeb33ef4afef64d96118b6b88869e3637fbcca2e026be3447af \
  target/restore/stratalint-restore-inputs.tar.gz | shasum -a 256 -c -
```

The command checks the pack SHA-256 before passing those same bytes to
Git in a private bare repository. It reads commit
`9f4354443e8c3688fbbcc0266b1744ca8f4c9030` without checking out or running
any archived code. It writes 107 regular files in path order, preserving
their contents and modes. The 52 projects in `tools/StrataLint.sln` each
contribute a project file and a sibling `packages.lock.json`. The other
members are the solution, `tools/tests/Directory.Build.props` and the
snapshot's Apache 2.0 license copied from `LICENSE` to `tools/LICENSE`.

[Verus](src/policy.rs) checks byte equality, Git types and modes, path
components, project and lock selection or rejection, and final counts. Git, SHA-256,
parsing, path resolution, sorting, tar, zlib and filesystem operations
are trusted. A failed build leaves the existing archive in place. Correct
the input and rerun the same command. Compare the result against the
#923 digest above before use. Rebuilding does not update any consumer pin.

## Reproducing the 16.3.0 audit failure

In a fresh checkout, pair the 16.3.0 version table with
[stratalint-restore-v0.1.0-alpha.1.pr.223](https://github.com/the-omega-institute/trureturing-harness-ci/releases/download/stratalint-restore-v0.1.0-alpha.1.pr.223/stratalint-restore-inputs.tar.gz).
This separate archive is 27,909 bytes, with SHA-256
`515aa4969110b311615b46a545911fb70b09dd1e2034b6fec2590dd4276f8be7`.
With warnings treated as errors, the [audit finding](https://github.com/advisories/GHSA-r5w3-c3gf-w53h)
stops restore with NU1903. To recover, select the 18.1.2 pair in a clean
checkout.
