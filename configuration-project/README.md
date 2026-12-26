# Configuration project

The installed `trureturing-admission` binary accepts one project identifier.
It needs no .NET runtime, source checkout or test assemblies.

```sh
cargo build --release --locked -j2
project=tools/tests/StrataLint.Configuration.Tests/StrataLint.Configuration.Tests.csproj
target/release/trureturing-admission project-test "$project"
target/release/trureturing-admission project-test "$project" --filter 'FullyQualifiedName~RouteSkeletonEmitsEditMe'
```

The project follows the [installed selector](https://github.com/the-omega-institute/trureturing-harness-ci/blob/4e80e077d9636240c72067448bf771b1a34634c3/ci-detect/tests/installed_project_test.py#L1312-L1314)
and the [pinned inputs and assertions](https://github.com/the-omega-institute/trureturing-tools/tree/0fec2a109572746575deca258deb22cbe4aa9116/tools/tests/StrataLint.Configuration.Tests).
The case table binds each complete input to an assertion. Repeated display
names keep separate row identities. Selection uses the shared project filter.

| Suite | Rows | Methods | Checks |
|---|---:|---:|---|
| RepositoryPolicyLoader | 19 | 4 | Canonical reloads and hashes, accepted spellings, failure reasons at both interfaces |
| Route | 41 | 14 | Manifest fields, formal coordinates, artifact selectors, routed GIDs, paths and skeleton |
| StrictSourcePath | 9 | 2 | Registration, scope, source shape and verifier |
| TypeModel | 150 | 30 | Path and GID grammar, resolution, composition, rule IDs and protected changes |

The two synthetic inputs come from TestFileMap. The Rust repository loader
constructs a validated policy in memory. Private fields restrict construction.
The tests use that policy even when the checkout has different Meta files.
RepositoryConfiguration owns the separate checkout-based tests. Route and
bootstrap coverage here is limited to the pinned cases.

Set `TEST_RESULTS_DIRECTORY` to retain an independent TRX for each invocation.
Success requires a nonempty selection, a complete passing report and delivery
of the acceptance line with the distinct method count. A failed assertion
returns 1 and preserves other results. Invalid arguments, empty selection,
report errors and undeliverable acceptance return 2.

## Verification

```sh
cargo fmt --check
cargo test --locked -j2
cargo clippy --locked --all-targets -j2 -- -D warnings
verus --crate-type=lib --no-cheating --no-external-by-default src/policy.rs -o target/libconfiguration_policy.rlib
```

Verus checks the project and filter decisions, rule grammar, snapshot
conditions, route and path comparisons, subdomain handling and verdict
given observations. The count includes imported policy functions. Parsing,
case enumeration, observations, report serialization and I/O depend on
review and tests. The package contains the executable, LICENSE and NOTICE.
