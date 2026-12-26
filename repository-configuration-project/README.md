# Repository configuration project

Run the standalone Rust selector from the checkout that supplies the policy files.
Use the `trureturing-admission` executable from this package. The project
path identifies the checks and does not need to exist on disk.

```sh
project=tools/tests/StrataLint.RepositoryConfiguration.Tests/StrataLint.RepositoryConfiguration.Tests.csproj
trureturing-admission project-test "$project"
```

The [snapshot fact](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.RepositoryConfiguration.Tests/RepositoryPolicyTests.cs)
loads Meta/FILEMAP.toml, only its named sibling fragments and Meta/domains.yaml
from the caller. It validates the original snapshot with both the loaded and
the reloaded canonical policy. Domain bytes must be canonical. The expanded
FILEMAP must round-trip without its fragments. Both capabilities and their
SHA-256 digests must agree. No path-admission pass participates in this fact.
The selector opens named documents relative to a directory handle. Reading
the directory listing is unnecessary. Its domain reader uses the repository
configuration mode of the shared YAML parser. Explicit keys include entries
with omitted values. A valid split key can preserve the route model while
changing the snapshot bytes. Admission and Actions keep their own rules.

The [three theory rows](https://github.com/the-omega-institute/trureturing-tools/blob/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.RepositoryConfiguration.Tests/RepositoryRouteTests.cs)
compute a Chronicle, paper recipe or frozen paper address and skeleton.
Each checks the GID inverse, absence of a policy match, SL-000, policy-aware
rejection and both invalid manifest variants. The library interface consumes
bytes and uses the existing parser, writer, coordinate and path rules.

Pass `--filter FILTER` to select a method by `FullyQualifiedName` or a theory
row by `DisplayName`. `TEST_RESULTS_DIRECTORY` retains a fresh invocation directory
with canonical.trx. Without it, the temporary report is removed on return.
A successful full run has four passed rows and two distinct methods in
the evidence line. Exit 1 indicates failed assertions. Exit 2 covers usage,
infrastructure and empty selection. Restore damaged checkout files before
retrying. For rollback, restore the previous selector package.

Run `cargo test --locked -j2` here. The integration executable invokes
the actual Rust selector with private synthetic inputs. The registered
Verus check covers the shared comparison functions, selection, byte
equalities, route decisions and method count given the observed inputs.
It does not verify filesystem reads, parser completeness, GID generation,
hashing or TRX serialization. The installed payload needs only the native
executable and its license.
