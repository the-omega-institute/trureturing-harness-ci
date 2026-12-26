# Build the native architecture component

Use the Rust toolchain in [rust-toolchain.toml](rust-toolchain.toml). Run the
following from this directory on Linux x86-64, Linux ARM64 or macOS ARM64.
The commands assume Cargo's default target directory. For an explicit
`CARGO_TARGET_DIR`, use its `release` directory for both binaries.

```sh
set -eu
cargo build --release --locked --bins
bin=target/release
digest=$(shasum -a 256 "$bin/trureturing-admission")
digest=${digest%% *}
out=$(mktemp -d)
"$bin/package-architecture" "$digest" "$out/architecture-command.tar.gz"
"$bin/package-architecture" "$digest" "$out/repeat.tar.gz"
cmp "$out/architecture-command.tar.gz" "$out/repeat.tar.gz"
mkdir "$out/install"
tar -xzf "$out/architecture-command.tar.gz" -C "$out/install"
cmp "$bin/trureturing-admission" "$out/install/trureturing-admission"
cmp LICENSE "$out/install/LICENSE"
```

## Inputs and publication

`package-architecture EXPECTED_SHA256 OUTPUT.tar.gz` takes the lowercase
SHA-256 recorded for the command from the trusted locked build. Preserve
that value independently when staging or retrying. Computing a new digest
from an untrusted replacement would defeat this check. The packager opens
only the sibling `trureturing-admission` as payload input. It requires a
regular file with owner execute permission and the platform's native magic.
The digest covers the bytes passed to the archive writer. The magic alone
does not establish build provenance.

The archive contains exactly two regular files in order.

| Path | Mode | Source |
| --- | --- | --- |
| `trureturing-admission` | `0755` | The verified release binary |
| `LICENSE` | `0644` | The component license and notices embedded at build time |

Timestamps and numeric owner IDs are zero. The destination parent must
already exist. The writer finishes a private archive in that directory
and publishes it without replacing any existing entry. On failure restore
the trusted command and retry with the original digest and an unused
output path. Extract into a fresh directory to keep the prior installation
available for rollback.

## Verification boundary

Run `cargo test --locked` and `cargo fmt --check`. The production Verus
checks in [policy.rs](src/policy.rs) cover source eligibility, byte-count
and digest comparisons, and the permitted member names and modes. File
observations, hash computation, archive encoding and publication are
checked separately.

This component supplies the native command and notices. It does not
supply reference metadata, source catalogs or a managed runtime.
A selection that requires unavailable authenticated data must fail.
See [the project contract](README.md) for invocation and input requirements.
Keep the component artifact separate from a qualified host release.
