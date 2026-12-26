# Architecture checkout

Use [`Checkout`](src/lib.rs) for live inventories with a caller-selected
absolute Git executable. Each method performs a new query. The standalone
enumeration functions retain their existing Git lookup. Use `file_path`
for direct registered lookup and `read_input` to open a selected file.
The latter applies lexical parent cancellation before resolving symlinks
and rejects special files. The original spelling remains the inventory key.

Linux and macOS library for the architecture runner. The caller supplies the
repository root for this call, the invoking checkout and a separate ordered,
unique map of registered sources. Every row is a `File` with a `String`
`relative_path` and a `PathBuf` `full_path`. Failures expose `kind` and `message`.
No command line, discovery of a test installation, or global checkout state is
needed by this API.

```text
root --> Git stage records + authenticated tools members --> existing files --> topology
  |
  +--> stage + others + release --> ordered probes --> validate aliases
                                                       |
checkout + registered --> append missing keys if same root --> optional prefix
                |
                +--> exact lookup first --> checkout fallback on miss
```

| Call | Result |
| --- | --- |
| `find_root(checkout)` | Validate the explicit absolute test checkout. Preserve the input spelling. |
| `file_path(checkout, registered, relative)` | First exact hit, even if the checkout or file is missing. On a miss, join the name to the validated checkout. |
| `enumerate(root, checkout, registered)` | Fresh effective files in UTF-16 ordinal order followed by unseen map keys in input order when the two roots match exactly. The live file wins a collision. Registered paths need not exist. |
| `enumerate_declared(root, checkout, registered, prefix)` | Perform the complete enumeration first, then retain names starting with the literal prefix and a slash. |
| `enumerate_tracked(root)` | The separate engine path for `TestProjectTopologyPolicy`. Sort index and release names together, retain overlaps, then apply file existence. No untracked input, projection checks or registration. `architecture-policy` adds missing registrations itself. |

The first two arguments to enumeration are `&Path`. The map is `&[File]`.
Names and prefixes are `&str`. All path and inventory results are owned.
`architecture-project` selects the catalog, resolves overrides and suppresses
deleted names before handing over the map. Callers keep that map for direct
access. A nested or temporary root gets its own inventory. No previous result
is returned after a failure.

## Source and limits

The reference is [Tools 372fa6de](https://github.com/the-omega-institute/trureturing-tools/tree/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools).
See `RepositoryLayout` and `CanonicalSources/RepositoryEnumeration/GitIndexRepositoryFiles`
in the architecture tests, and `Runtime/GitRepositorySnapshotReader`,
`Snapshot/GitIndexRepositoryFiles`, `Snapshot/ToolsRelease` and the FILEMAP
policy in the engine. The explicit checkout corresponds to the configured
runner. Test assembly discovery, manifest deserialization, project selection,
source filters and dispatch belong to the caller.

The current projection removes dot segments lexically before invoking Git,
without following links. The topology route passes the original working directory
to Git. Both routes probe file existence and the local pin using the lexical root.
Checkout equality and returned paths preserve the supplied spelling.

Stage records are streamed and require a terminating NUL. Other files use Git's
standard excludes. Each Git
invocation has a 120 second deadline. Diagnostics and the separate untracked
output each have a 64 MiB limit. The current projection checks all supported
paths and modes before prefix selection. It reads policy documents and native
link targets, validates exact declarations against the same snapshot and omits
directory aliases. It does not open ordinary source bodies. Unix FIFOs and
sockets can appear in metadata-only listings. Policy documents, the tools pin
and the archive require regular bodies. A dangling tools pin fails the read
even when Git ignores the path. JSON pins allow at most 64 nested containers,
including the root and values of ignored or repeated keys. The library
authenticates the local archive against its SHA-256 pin on every read.
Only inventory and execute mode are used
for ordinary release members. The library never installs files.
The public fixture reader in `ci-detect` rejects links and lacks these release
semantics. The repository path automaton follows that crate's policy.

`src/policy.rs` is compiled into the library. Strict Verus checks first lookup,
the comparator, lexical root reduction, JSON depth, prefix and segment rules,
exact ordered additions given prior
membership, record acceptance, file existence, the distinction between metadata
and body reads, release decisions, target resolution steps, coverage and link
outcomes. Git and OS observations, decoding,
TOML, JSON, regex and archive parsing, hashing, container operations, ordering
by the standard sort, process cleanup and adapter wiring remain outside that
proof. Native parser and OS error text can differ from managed diagnostics.
The Git calls and filesystem probes do not form an atomic snapshot during
concurrent writes.

## Checks

Run the Cargo commands in this directory with an isolated target and the
locked dependencies available offline.

```sh
cargo metadata --locked --offline --format-version 1
cargo fmt --check
cargo clippy --locked --offline --all-targets --all-features -j2 -- -D warnings
cargo test --locked --offline -j2
cargo build --release --locked --offline -j2
verus --crate-type=lib --no-cheating --no-external-by-default src/policy.rs -o "$TMPDIR/architecture-checkout.rlib"
```
