# trureturing-ci-detect

Run `trureturing-ci-detect CHANGED_PATHS` from a trureturing Git checkout with the pinned `chrono-ci` on PATH. The command reads `Meta/ci-units.json` and a NUL-delimited manifest. It appends job hits, report and delta decisions, and the SHA-256 of the input registry to `GITHUB_OUTPUT`. The `CI_SELECTION` log records the candidate tree, event purpose and optional `CI_BASE`. Invalid contracts, paths, selector results or output destinations return 2.

The production Verus functions check the exclusive project/command choice and the current job's report, delta and source-delta predicates. Chrono CI selects the named path scopes. JSON parsing, Git tree identity, hashing, filesystem reads and Actions output are native inputs and effects.
