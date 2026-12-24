# Managed solution source for contributors

## Host test checkout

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

## Standalone solution builds

The [build instructions](https://github.com/the-omega-institute/trureturing/issues/46650)
use a separate checkout of the whole repository. The host test snapshot
and the locked restore inputs cannot supply either build. Use the two
assets of `solution-source-v0.1.0-alpha.2.pr.887`. Each contains the original
commit and its complete tree, including the SDK configuration, dependency
locks, build scripts and licenses. Parent history is excluded.

| Input | Default build | Earlier build |
| --- | --- | --- |
| File | `tools-229.pack` | `tools-226.pack` |
| Original tag | `v0.1.1-pr.229.347.gae0a5e284599` | `v0.1.1-pr.226.346.g0a658f91eff9` |
| Commit | `ae0a5e284599a346f13c5322746dcb4fe832145b` | `0a658f91eff9817229c49edb17493205a8c4a109` |
| Root tree | `bbf4ab376de005da89cecf15a452f9fbf34615d9` | `05ce623fca6584bc6213564150c969f41cc8a03f` |
| Bytes | 3,455,065 | 3,474,980 |
| SHA-256 | `11014fc5aec4bfb4cb19617f5c6cff169c164ce14d5d1cc34fcaf6e23ecfd7ae` | `16c33865321a24b952736668ef390e190d3438936d7f4800b4cb384fbf49dfde` |
| Git objects | 1,696 | 1,701 |
| Files | 1,486 | 1,493 |
| Projects | 51 | 52 |

Verify the download digest before indexing the pack. Use the selected
commit as the shallow boundary, restore the original tag locally and
check out that tag in a new directory. Confirm HEAD and the full index
before running `make -C tools dotnet`. Keep restore failures visible.
The standalone checkout does not need a host test marker.

## Locked builds with YamlDotNet 18.1.2

The [dependency repair](https://github.com/the-omega-institute/trureturing/issues/46653)
uses the three files in `solution-source-v0.1.0-alpha.3.pr.896`. Each snapshot
has the corresponding original commit above as its parent. Only
`Directory.Packages.props` and the locks that reference YamlDotNet change.
The pack contains the new commit and its complete tree. The original
releases remain available for reproducing the 16.3.0 audit failure.

| Input | Contributor test (#213) | Earlier build (#226) | Default build (#229) |
| --- | --- | --- | --- |
| Asset | `tools-213.pack` | `tools-226.pack` | `tools-229.pack` |
| Commit | `a9ef1201911eaf9f43ea8f08b2b1c3456ab8ca65` | `9f4354443e8c3688fbbcc0266b1744ca8f4c9030` | `f0da65d79f644e9d8845264b2d50181e180fd348` |
| SHA-256 | `d261d82f9689c5ba51ff6d50efe465b4711d9d8a9920586ad73ce46fb08a65f9` | `cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef` | `a875ca4418207de3da7f3b2a34ba6f69ff07dce6e42d670878438f19543fd7d6` |
| Updated locks | 35 | 36 | 35 |

Verify the digest and use the new commit as the shallow boundary.
For a standalone checkout, use the local tag `solution-226-yamldotnet-18.1.2`
or `solution-229-yamldotnet-18.1.2` and run `make -C tools dotnet` as above.
For the full test, restore the #213 tools tree
`b9bea881c4a3f16d7bdadd386f6b68c913ff399d` with the host's 18.1.2 version
table. Keep the source marker, index checks and unfiltered test command.
When replaying the old test, restore its version table along with the old
snapshot. Keep NuGet auditing enabled in both cases.

## Lean build lock fixture

[Issue #898](https://github.com/the-omega-institute/trureturing-harness-ci/issues/898)
provides a separate contributor test input in
`solution-source-v0.1.0-alpha.4.pr.898`. The [reviewable change](lean-build-lock.patch) from the
#896 test snapshot affects only `tools/tests/StrataLint.LeanCacheScript.Tests/Fixtures/lean_build_lock_contract.py`.
It copies the host's real Lake manifests, toolchain and mise profiles before
invoking `make lean`. Each test limits Git discovery to the temporary
directory and uses private mise state and shims. The direct wrapper, test
producer, assertions and 10-second process guard remain in place.

| Input | Value |
| --- | --- |
| Asset | `tools-213.pack` |
| SHA-256 | `234adf18fd335035374bbde164d11be21f517a11c4c35f4f0ef52f7d33168817` |
| Shallow commit | `ce88e8014af2488eac59a71e9539e1fa82c76ac5` |
| Root tree | `69e47fb17e780f6dd4e34ef3549885c3a895238e` |
| Tools tree | `0762c01ebc9f3b06b512ca5b8623b65d26fa4421` |

Follow the locked restore procedure above. Compare the two commits in a
repository containing both packs with `git diff a9ef1201 ce88e801 -- tools`.
To reproduce the previous failure, select the #896 test pack and its original
digest and revision in a fresh checkout. Keep the 18.1.2 version table in
both runs. This change leaves the two standalone builds on #896.

## Contributor fixtures for deposit, cache and project registration

Use `solution-source-v0.1.0-alpha.5.pr.902` for the private contributor
test only. Keep both standalone builds on #896. The [test changes](fixtures.patch)
apply to the #898 tree. The [registry change](registry.patch) applies to
the host registry at [27d5c177](https://github.com/the-omega-institute/trureturing/blob/27d5c177015505db397401bbb3bea45b7bcf641d/Meta/engineering-projects.json).
The snapshot includes the resulting registry alongside the tools tree.

| Input | Value |
| --- | --- |
| Asset | `tools-213.pack`, 3,456,395 bytes, 1,699 objects |
| SHA-256 | `a696287cf19ce97def00f2846b73fd86fec8242de991e11ba8aa26dcfdb1bce5` |
| Shallow commit | `fe93ca158a6f55e2270cb59feee03be2429beaf4` |
| Root tree | `a8bca6b8f479b5f48e9e46a87e425b8ab58d9a76` |
| Tools tree | `3c5408bb6f43fc98daea3b511ae58594330918b3` |
| Registry SHA-256 | `ef2311818ed09457410445931411e213603bdd11d3631f12b137554ff5e54f98` |

- [Deposit tests](https://github.com/the-omega-institute/trureturing-harness-ci/issues/902)
  supply the manifests and profiles needed by the public Make route. The freeze
  fixture uses a synthetic scoped report and doubles dependency measurement.
  The two utility cases still run Lean.
- [Cache tests](https://github.com/the-omega-institute/trureturing-harness-ci/issues/903)
  exercise the current Make parameters against a private transport. They
  check both scoped and complete recovery. The two tests for local assets
  and slow transfers copy the host’s pinned fetch profiles into their temporary
  checkouts. The tests do not publish to GitHub.
- [Project checks](https://github.com/the-omega-institute/trureturing-harness-ci/issues/904)
  need the HeaderScript entry for the historical 53-project solution. Apply
  the paired registry only in the disposable host clone. Reject a changed
  host registry or a different file type before writing. Leave the production
  registry unchanged.

Verify the digest, shallow commit and both trees before running the same
unfiltered test with YamlDotNet 18.1.2. For rollback, use #898 in a new
private clone with the host registry. Compare test identities and outcomes
even when unrelated failures cause a nonzero exit.

## Contributor fixtures for worktrees and deposit replay

Use `solution-source-v0.1.0-alpha.6.pr.908` for the private contributor test.
The [test patch](worktree-deposit.patch) applies to the #902 input.
It leaves the private registry, all project locks and the two standalone
builds unchanged.

| Input | Value |
| --- | --- |
| Asset | `tools-213.pack`, 3,459,936 bytes, 1,699 objects |
| SHA-256 | `28a7f54a678d154105a7cca81ad6725370389415c78651da3ca82eed5259a513` |
| Shallow commit | `ecd4c27843ae562a3bea777970b99fbd34cfd4ab` |
| Root tree | `6f45589a74d37414ddcec44abf933f4508277cbe` |
| Tools tree | `5209e4c557ba73f57d38ae672801aa8fab2bd8d5` |
| Registry SHA-256 | `ef2311818ed09457410445931411e213603bdd11d3631f12b137554ff5e54f98` |

- [Worktree lifecycle](https://github.com/the-omega-institute/trureturing-harness-ci/issues/906)
  uses the host policy, Inspector manifests and pinned tool profiles.
  The Make tests record allocation and mark-stale arguments. Separate
  lifecycle tests keep the actual lease and cleanup checks.
- [Named removal](https://github.com/the-omega-institute/trureturing-harness-ci/issues/908)
  runs the host Make recipe with isolated recorders. It checks literal
  arguments, the pending query and propagation of classified failures.
  The recorders never delete a checkout.
- [Freeze replay](https://github.com/the-omega-institute/trureturing-harness-ci/issues/909)
  checks the packaged command through Make and the historical script
  separately. The packaged fixture uses synthetic reports and a measurement
  substitute. It checks the first freeze and replay with an unchanged pin.

Verify the digest and both trees before testing. To roll back, restore the
#902 snapshot in a fresh private clone and repeat the unfiltered test.
Compare all test IDs and outcomes, including any remaining failures.

## Contributor fixtures for Lean, cache and standalone bootstrap

The [patch](lean-contributor.patch) applies to the #908 test input. It
keeps the project set, private registry, version table and dependency
locks unchanged. Use `solution-source-v0.1.0-alpha.7.pr.907` only with
the full contributor test.

| Input | Value |
| --- | --- |
| Asset | `tools-213.pack`, 3,469,273 bytes, 1,701 objects |
| SHA-256 | `71f4fcce5124e6e87d847d22d3745ebd85e8845496e6cc0dd578440861fd4e39` |
| Shallow commit | `684c96c0c0670c7a393f12fc8491456b1793e5b6` |
| Root tree | `27cbcd8a38c5efdbd83f1c696b2c379f90481888` |
| Tools tree | `1a723ef01a430f4ab64d55388bb2db6fc7a3a94a` |
| Registry SHA-256 | `ef2311818ed09457410445931411e213603bdd11d3631f12b137554ff5e54f98` |

- [Lean fixtures](https://github.com/the-omega-institute/trureturing-harness-ci/issues/907)
  separate the temporary runtime installation from the source and cache
  under test. Make installs the Reg tools before either lookup. The host
  tests use its real Makefile and record calls at the program boundary.
  The downstream replay selects `native-report.mk` explicitly. During
  cache preparation the private launcher passes the test workspace to
  the pinned driver and runs the test's Python interpreter.
- [Make dispatch](https://github.com/the-omega-institute/trureturing-harness-ci/issues/911)
  checks PR arguments, the Scribe entry and the cache restore option.
  The option tests record the handoff and exercise the historical script.
  They do not contact GitHub.
- [Standalone bootstrap](https://github.com/the-omega-institute/trureturing-harness-ci/issues/912)
  checks both the historical source bootstrap and the public prebuilt
  entry. A test producer and Lake recorder capture the call sequence.

Verify the digest and both trees before running the unfiltered solution.
To roll back, use the #908 URL, digest and commit in a new private checkout.
Compare test IDs, display names and outcomes. Keep the standalone builds
on #896.

## Contributor checks for Make dispatch and disk admission

Apply the [patch](workflow-dispatch.patch) to the #907 input for the full
contributor test. It changes two test files. The project list, locks, host
Makefile and production worktree policy are unchanged. The prerelease is
`solution-source-v0.1.0-alpha.8.pr.915`.

| Input | Value |
| --- | --- |
| Asset | `tools-213.pack`, 3,480,718 bytes, 1,701 objects |
| SHA-256 | `c1e004a41de6de59e1a6f835359b460f4ef5dd2b2fa06727dda8898ef7bc82cf` |
| Shallow commit | `1f15b5e0ea79822d37f45d67c7374513f420974b` |
| Root tree | `f91ce5eb281eee7c53f3ea3db396272b04ecd39c` |
| Tools tree | `af4212fcdb3a9295cd74b7457542a873d2f00a89` |
| Registry SHA-256 | `ef2311818ed09457410445931411e213603bdd11d3631f12b137554ff5e54f98` |

- [Make dispatch](https://github.com/the-omega-institute/trureturing-harness-ci/issues/915)
  checks a separate list of 66 default targets and 31 help lines. A dry
  run substitutes the recipe shell to prevent recursive execution. It
  checks command order, arguments and order-only prerequisites. Recipe
  previews retain the 64 KiB limit. Only the Make database query uses
  the 1 MiB limit. The historical caller keeps its
  own recipe checks. The preview does not open a PR or publish a release.
- [Low disk admission](https://github.com/the-omega-institute/trureturing-harness-ci/issues/916)
  exercises the bundled script with its historical caller. Separately,
  the current host Makefile passes the selected destination, override
  and identity arguments to a recorder. Its exit values test propagation
  only. Check the installed allocator separately for real policy decisions.

Verify the pack and both trees before running the unfiltered solution.
For rollback, restore the #907 URL, digest and commit together in a new
private checkout. Compare all test IDs, names and outcomes. Keep the two
standalone builds on #896.

## Whole-repository FILEMAP check for the contributor solution

The five tests tracked by [#914](https://github.com/the-omega-institute/trureturing-harness-ci/issues/914)
use the original managed test IDs. Four need registrations that belong
only to the private snapshot. The fifth checks the whole repository.
The retired checker cannot read all the current role bindings. The
[contributor command](../solution-filemap/src/main.rs) runs the host's
unscoped `make -f Makefile filemap-conform` with its registered readers,
then runs the unfiltered managed solution in the same checkout.

Apply [filemap.patch](filemap.patch) to the #915 input. Copy the locked
manifest, Rust toolchain and production `src/` from `solution-filemap/` to
`Meta/solution-filemap/` in the snapshot. The host unpacks this directory
under the private clone's Git directory. Run the built command at the
clone root with the two full commit IDs, host first. Keep the caller's
checkout, the standalone build inputs and the production registry intact.

| Private test snapshot | Value |
| --- | --- |
| Release | `solution-source-v0.1.0-alpha.9.pr.914` |
| Asset | `tools-213.pack`, 3,496,423 bytes, 1,712 objects |
| SHA-256 | `8c68e6d7b89d3fcc8f779e77b164bba516a15b2a90cc8c5643cc834f69e694f6` |
| Shallow commit | `b4a330775e37a79d57610976645c00defd86e5cb` |
| Root tree | `e5faf65a796df927ce0636977c0cc62f2d3289b5` |
| Tools tree | `edd32aa01f46c74ee3b3b8ea24ccad3301456cb6` |

Before the first Git command the host rejects inherited Git repository
overrides, including an empty or absolute index override. Use a clean shell.
The Rust command rejects inherited results, Make filters and MSBuild test
selection properties regardless of the latter's casing. It checks the detached
host, the pinned tool files and the producer configuration. Only the
expected FILEMAP base in HEAD, index and working copy admits the 327
private registrations. A changed checkout stops dispatch. An ordinary
FILEMAP failure still runs the solution. Inspect the command's reported
directory for the original status, stdout and stderr. The test checks
the current binding and requires an empty findings stream and exit 0.
Revert to the complete #915 preparation and test command in a new
private clone to roll back.

[Production policy](../solution-filemap/src/policy.rs) is verified with
Verus. `same_input` compares two 32-byte observations. `finish` preserves
a nonzero solution status, then a failed check. Success requires both
commands to succeed, no findings and stable inputs. The verified functions
trust the observations supplied by the caller. The command relies on Git,
the filesystem, the Rust toolchain, SHA-256, the pinned readers and the
process runner. It checks Git-visible files, modes and link targets before
and after inspection and after the tests. This cannot detect a transient
change between observations or authenticate a separately launched DLL.
Use only the complete command as evidence.
