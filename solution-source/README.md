# Managed solution source for contributor tests

The [host's full solution test](https://github.com/the-omega-institute/trureturing/issues/41866)
restores the selected `tools/` tree into the index of a private host clone.
The nested report preparation checks the source commit, indexed tree and
working copy of `lean-inspector/build_inputs.py`. A file archive cannot
supply that commit. The [locked restore inputs](../restore-inputs/README.md)
serve a separate command.

The release `solution-source-v0.1.0-alpha.1.pr.213` carries `tools-213.pack`.
It contains the public [source commit](https://github.com/the-omega-institute/trureturing-tools/commit/df78500cb7a36e40b40eae6c09ad25d1a66f8306)
from tag `v0.1.1-pr.213.357.gdf78500cb7a3` and its complete tree including
the Apache 2.0 license. The two parent commits are outside the snapshot.

| Input | Value |
| --- | --- |
| SHA-256 of the 3,449,726-byte pack | `f577766e5c0c5568529d9e8203028ee2464bdffd7312ad856e44559594281095` |
| Root tree | `c4625b3342ded68807bd573a2b643e47fbac7e12` |
| Indexed `tools/` tree, 1,429 files | `2a1c0e07d276059fe935c8e7c17e87fecac2d13f` |

Verify the download digest before indexing it in an empty private bare
repository. Mark the pinned commit as the shallow boundary, point a local
ref at it and fetch that commit at depth one from the private repository.
The host verifies the fetched commit before restoring the tools tree.
A damaged input must stop preparation without fetching a different revision.

For release verification, enumerate the 1,697 distinct objects reachable
from that single shallow commit. Compare the list with the downloaded
pack and run `git fsck --strict` in the isolated repository. Check that
the tracked files and modes match the original checkout. A mismatched
commit, modified index or changed preparation script must still stop the
host before it invokes the script. Keep the existing solution membership,
test failures and evidence checks unchanged.
