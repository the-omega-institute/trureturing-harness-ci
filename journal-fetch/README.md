# Journal volume fetch

Run `trureturing-journal-fetch jis VOLUME DIRECTORY` or
`trureturing-journal-fetch integers VOLUME DIRECTORY` to prepare a volume for
open-problem screening. The directory defaults to the current directory. The
operator uses curl to read the JIS or INTEGERS index and its matching PDF
links, and uses the installed Poppler `pdftotext` to extract each paper.
The volume index, sorted path list and journal-prefixed text files are retained.
A repeated run skips papers with nonempty text. A failed transfer or conversion
leaves the paper eligible for another run. The summary counts named text files.

Rust implements the publication-specific path rules and names, resume check and
temporary-file lifecycle. Verus checks the completed-output and publication
decisions in `src/policy.rs`. The publisher's index and PDFs, curl, Poppler and
the filesystem supply external inputs. [Round 73 workflow](https://github.com/the-omega-institute/trureturing/pull/9299)
