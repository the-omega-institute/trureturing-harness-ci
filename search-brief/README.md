# Research search briefs

Run `trureturing-search-brief SEAT_ID OUT [deep|quick] [WINDOW]` from the research checkout. The renderer fetches its `origin/dev`, searches the checkout's open GitHub issues through `gh`, and writes the selected template with that revision and the deduplicated list. Oracle seats receive extracted source identifiers or the first 70 Unicode characters of a title. Quick briefs accept a four-digit year/month pair such as `2601` or a range such as `2512-2601`. The default covers the previous and current calendar months.

The process trusts the Git remote, GitHub CLI responses, local date, template text and filesystem writes. The executable uses the same `classify_window` function as Verus. Its specification admits exactly the ordered intervals with two valid calendar months, and distinguishes reversed intervals from invalid months. The three native platform builds exercise the CLI. Linux x86_64 and macOS arm64 also run the pinned Verus verifier.

The two positional renderer templates come from the Apache-2.0 tools release and are embedded byte-for-byte. [Source templates](https://github.com/the-omega-institute/trureturing-tools/tree/65f6de092fe96c3e0dc05921fea775e84615826f/tools/scripts/agent/openproblem/templates)
