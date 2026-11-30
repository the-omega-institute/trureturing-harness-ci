# trureturing CI adapters

The host uses its candidate `Meta/ci-units.json` and the NUL-terminated paths from its verified Git endpoints to select the FILEMAP unit. Build with `cargo build --release --locked` and run `trureturing-ci select-filemap CONTRACT CHANGED_PATHS`. The CLI writes a JSON boolean and exits 2 on input errors.

Shared and FILEMAP include patterns and FILEMAP exclusions use the host's whole-path wildcard syntax. A path is eligible when an include matches and no exclusion matches. The verified production function `policy::selects_path` accepts exactly when at least one path is eligible. Obtaining both Git endpoints and changed paths, reading and parsing the host contract, and matching patterns with the pinned Rust regex crate are trusted inputs to that proof. The host also validates its broader registry when scheduling the other CI units.

The earlier entry is `tools/scripts/workflow/ci_contract.py` in trureturing-tools. The transition compares the FILEMAP result with that entry on the same host candidate. Chrono judge-routes and judge-projects plan the operation and read its process receipt.
