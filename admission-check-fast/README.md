# Admission check-fast

The [host Make target](https://github.com/the-omega-institute/trureturing/blob/2d07d4536a2357e877bb01b9088810b550361749/Makefile#L238-L241)
runs `trureturing-admission check-fast` in the repository root. This installation
serves that command alone. It needs Git and the .NET SDK on PATH.

## Build and distribution

Use the [check-fast workflow](../.github/workflows/admission-check-fast.yml)
with the pinned Rust toolchain, Git and SDK 10.0.103. Build from this directory.

```sh
cargo fmt --check
cargo test --locked -j2
cargo build --release --locked -j2
target/release/package-check-fast /path/to/tools-226.pack /path/to/trureturing-admission-linux-x86_64.tar.gz
```

Supply the [Harness CI source pack from #896](../solution-source/README.md#locked-builds-with-yamldotnet-1812)
and a new archive path for the target platform. The packager verifies SHA-256
before indexing the bytes in a private bare repository. It extracts the
[inputs](inputs.txt) from commit `9f4354443e8c3688fbbcc0266b1744ca8f4c9030`.
These include the four test sources, their full projects and project
references, the CLI resources, SDK settings, YamlDotNet 18.1.2 locks,
original Make filter and policy files. NuGet auditing remains enabled.
Packaging stops if an input is missing, the locked build fails or a managed
DLL selected for this suite is missing. The archive includes the managed
`QuestPDF.dll`. The selected assertions do not use the native runtime
targets listed in the manifests, including QuestPDF's native libraries,
so the packager leaves those targets out of the archive. The packager
publishes the archive only after compression succeeds.

The SDK builds the three test projects and their dependencies. Their runtime
manifests determine the DLLs shared with the CLI. The package
also contains the VSTest adapter, runtime settings, policy inputs, licenses
and Rust command. Keep the assemblies under `check-fast/assemblies` so mise
discovers the executable in the installation root. The build needs no Tools
checkout, aggregate installation or historical admission executable.

## Execution and recovery

The [original driver](https://github.com/the-omega-institute/trureturing-harness-ci/blob/b9d670879cb1e5a3bb254741519985322d798c6f/ci-detect/src/check_fast.rs)
defines filter parsing, overlay precedence and invocation isolation. The host
Makefile must declare the published selection exactly once. The command stages
the host Makefile as `tools/Makefile` in a private tree. A local policy file
overrides its packaged counterpart. With `tools/StrataLint.sln` present all
four local files are mandatory, including `global.json`.

VSTest runs the capacity command regressions, Roslyn repository IO policy,
banned API coverage and Make filter check. The production CLI and Git remain
part of the indexed-file regressions. A successful run calls the
[shared Rust verifier](../trx-evidence/README.md) on the same results
directory. The CLI dependency graph still contains TestEvidence as a
library. Verification runs within the operator. VSTest inherits both
streams and its nonzero status propagates unchanged. A signal without an
exit status, verification error, usage error or staging failure returns 2.
Verus covers byte equality, the decision to proceed to verification and
the [TRX policies](../trx-evidence/src/policy.rs). Git, SHA-256, file access,
SDK builds, process execution, test discovery, assertions and XML decoding
remain trusted.

Set `TEST_RESULTS_DIRECTORY` to retain a distinct `invocation.*` directory
per call. Otherwise normal exit removes the private results. After interruption,
an incomplete invocation can remain. Rerun in a new invocation. Inspect the
actual TRX identities and outcomes when qualifying a release. The verifier
checks evidence consistency and positive execution. It does not enforce a
fixed count of 26.

To roll back, restore the host's `Meta/admission-check-fast/mise.toml` with
its original #186 version and platform digests, then rerun `make check-fast`.
Other admission profiles are independent.
