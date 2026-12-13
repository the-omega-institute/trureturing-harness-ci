# OEIS preregistration readings

Run `trureturing-prereg-readings A123456 [extra-grep-pattern ...]` from the trureturing checkout. The command prints the OEIS entry, settlement markers belonging to each stated conjecture, the arXiv OpenSearch total, matches in the fetched origin/dev revision, and matches in the local Mathlib sources. With no extra pattern the Mathlib section records that no declaration search was requested.

The entry and scanner use the same identified OEIS response. The scanner processes comment lines followed by formula lines, in source order within each field. An explicit conjecture can carry its own settlement marker. Subsequent markers belong to that conjecture until another conjecture begins. These lexical observations support a literature search. Reading the cited papers and determining the mathematical status of the statement require separate evidence.

The process exits 0 when all five readings are available, 3 when a requested reading is unavailable and 2 for invalid invocation or missing prerequisites. Each result distinguishes a successful search with zero matches from a failed request or an invalid search pattern. The executable reads Git, curl and grep results, Git and Mathlib files, the system clock, OEIS text and arXiv Atom XML as external inputs.

The CLI uses the production functions in `src/policy.rs` to decide which lines start a conjecture, which observed arXiv responses are readable, and whether all requested readings completed. The workflow runs Verus on this file with the repository's pinned verifier. Native tests cover marker attribution across multiple conjectures and the XML parser's acceptance of unique numeric totals. [Original readings and scanner](https://github.com/the-omega-institute/trureturing-tools/tree/65f6de092fe96c3e0dc05921fea775e84615826f/tools/scripts/agent/openproblem)

## Candidate mining

Run `trureturing-prereg-readings mine [--pages N] [--json] [--exclude A123456,A234567] QUERY ...` from the consuming checkout. Each query searches two OEIS pages by default and retains the first occurrence of each identifier. For each entry the miner uses the same per-statement settlement scanner as the preregistration command. Candidates appear in first-query order with their unmarked conjecture lines. `mine --selftest` exercises the filter and reports the number of known identifiers in the current checkout.

The historical miner checks the tracked working-tree content in Problems, D5, Library and tools/scripts/agent/openproblem/SCREENED-OUT.md. The native entry uses Git with those paths so historical checkouts keep their tracked-journal exclusions and an ignored installation contributes zero matches. Explicit exclusions and previously emitted identifiers are skipped. Git, its working tree, curl, the OEIS search pages and entries are external inputs. The production Verus policies decide candidate eligibility and the final status when one or more searches fail.

A completed search, including an empty result, exits 0. Invalid options exit 2. When a search fails and the other queries supply no candidate, the command exits 3. A partial failure with a retained candidate exits 0 and preserves the search diagnostic on stderr. [Original miner](https://github.com/the-omega-institute/trureturing-tools/blob/df78500cb7a36e40b40eae6c09ad25d1a66f8306/tools/scripts/agent/openproblem/candidate-mine.py) · [Registered working-tree comparison](https://github.com/the-omega-institute/trureturing/issues/36447#issuecomment-7600785670)

## Conjecture scanner

Run `trureturing-prereg-readings scan --ids A211417,A397356` for the settlement readings used by TARGET-GATES. The scanner also accepts a search query and an optional page count, and `scan --selftest` runs the four original named fixtures. It reports each conjecture together with the settlement lines in its own section.

## External prior art

Run `trureturing-prereg-readings prior-art A397349 A000045` before dispatching an OEIS research target. The command reads the GitHub CLI's default-branch trees for SequenceLib and Formal Conjectures. It reports matching definitions and open statements with their paths, indicates the highest indexed SequenceLib number, and reports the path-search limitation for lean-proofs. The original three repository environment variables remain available for operators using a mirror.

The command exits 3 when it finds a matching path, 0 after a complete search with zero matches, and 2 for an invalid identifier or an unavailable reading. It validates the full argument list before fetching either tree. The production Verus functions verify the four-fifths coverage threshold for both tree paths and recognizable indexed entries, and the exit status selected after a complete search. GitHub's reported tree completeness, path contents, the JSON parser and the GitHub CLI are trusted external inputs. [Original probe](https://github.com/the-omega-institute/trureturing/pull/7328) · [Research decision using the A227721 definition](https://github.com/the-omega-institute/trureturing/issues/26829#issuecomment-6656266229)

## Repository prior art

Run `trureturing-prereg-readings repository-prior-art TERM [TERM ...]` from the checkout before dispatching a research seat. Each term searches tracked D5, Blueprint and Library files in the selected Git tree, open pull requests and remote branch names. Older trees containing `docs/develop/theory` also search that directory, as the original script did before the theory volumes moved. `PRIOR_ART_BASE` selects the revision and defaults to `origin/dev`. `PRIOR_ART_REPO` selects the GitHub repository and defaults to `the-omega-institute/trureturing`.

The report counts each nonempty surface once per term. A count above zero exits 3. An empty count exits 0. Its scope follows the original operator command, which skips open pull requests if the GitHub CLI is absent and treats an unsuccessful search with empty output as empty. Invalid invocation, a missing Git binary or an unavailable base revision exits 2. Verus verifies production surface accounting and the result code. Git reads, remote refs, GitHub query results and the operating system's regex matching enter as external inputs. [Original three-term operator reading](https://github.com/the-omega-institute/trureturing/pull/20182) · [Empty operator search](https://github.com/the-omega-institute/trureturing/pull/6974)
