# Architecture test project

The host selects this installation for one exact `make test-project` path.
Other projects keep their own installation. The executable runs the
ArchitectureTests assembly against the invoking checkout and checks the
result with TestEvidence. Git and the .NET SDK on the caller's path remain
part of the runtime contract.

```sh
trureturing-admission project-test tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj
trureturing-admission project-test --built-assembly /path/to/StrataLint.ArchitectureTests.dll --filter 'FullyQualifiedName~TestProjectTopologyPolicyTests'
```

Both forms accept a single optional nonempty VSTest filter. Each
invocation owns its results directory. Set `TEST_RESULTS_DIRECTORY` to
retain the child directory and its `canonical.trx`. VSTest failure
propagates directly. After VSTest success the verifier must find test
results for the requested assembly. An empty selection fails verification.

## Native execution library

The installed command still uses VSTest. The Rust library in
[execution.rs](src/execution.rs) accepts a filter predicate over 53
canonical case identities. Its catalog contains the assembly stem, class,
method, display name and test UUID. The fixture in
[execution tests](tests/execution.rs) checks the SHA-256 of the sorted
five-field, tab-delimited UTF-8 records with LF terminators.

Call `Plan::select` before executing any methods and `Plan::start` once
per invocation. Execute the cases in plan order. Pass the identity and
outcome returned by each implementation to `Execution::record`. An
unexpected identity invalidates that invocation permanently. Treat
`finish()` returning `None` as infrastructure failure, including for an
empty selection or missing result.

A complete run counts executed cases and distinct executed methods
separately. Errors have exit 2. An assertion failure has exit 1 even if
another case hit a hang guard. An unresolved skip with no assertion
failure has exit 2. Every selected case must pass for exit 0.
Decisions use actual observations independently of XML export.

Verus checks each position and identity comparison, the distinct method
count over the supplied identities, the executed-state predicate and
the status reduction. The static catalog, filter implementation, method
dispatch, construction of observations and storage of rows are outside
these proofs.

## Source selection

`Meta/admission-selftest/source.json` chooses the revision and pins its
inventory. Earlier checkouts can select a revision with
`Meta/tools-release.json`. The package includes four inventories, their
architecture catalogs and content-addressed source files. A tracked file,
including a missing tracked file or staged deletion, takes precedence over
the installed copy. The runner also respects checkout overrides and the
authenticated historical installation. When neither selector exists the
runner leaves source discovery to the assembly.

The host pins the complete installation archive. The inventory digest
covers the inventory. It does not authenticate each subsequent filesystem
read. Restore the previous architecture profile as a unit to roll back.

## Reproduce the package

Follow the [managed build](BUILD.md) for the exact source, locks, SDK and
license inputs. Run the commands below from this directory with
`source_pack` set to the absolute path of CI's pinned `tools-226.pack` and
`work` set to an empty absolute scratch directory.

```sh
(cd ../admission-selftest && cargo build --release --locked &&
  target/release/package-selftest "$work/selftest.tar.gz")
(cd ../architecture-inputs && cargo build --release --locked &&
  target/release/package-architecture-inputs "$work/selftest.tar.gz" "$work/catalog.tar.gz")
cargo test --locked
cargo build --release --locked
target/release/build-architecture-assemblies "$source_pack" "$work/assemblies"
target/release/package-architecture "$work/assemblies" "$work/catalog.tar.gz" "$work/install.tar.gz"
```

The packager checks the complete catalog archive digest and the sorted
[runtime file list](assemblies.txt). It publishes a new file only after
the gzip stream is complete. The builder supplies the assembly contents.
The [workflow](../.github/workflows/architecture-project.yml) compares
two packages on each supported platform, including a build through a
temporary directory alias.

## Verification boundary

The [Verus module](src/policy.rs) checks byte equality, the logical
selector and option shape, the prepared filename mapping, source
precedence and VSTest status propagation. The runner uses those functions
in production. Argument decoding, process execution, Git, filesystem I/O,
hashing, serialization, archive handling, managed assertions and TRX
interpretation remain trusted. The tests replace external programs at the
process boundary. Use the host Make target for real checkout comparisons.
