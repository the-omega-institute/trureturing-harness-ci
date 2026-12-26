# Architecture worktree copy policy

The native library `architecture_copy_policy` implements the two methods of
[WorktreeCopyPolicyTests](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/tests/StrataLint.ArchitectureTests/WorktreeCopyPolicyTests.cs#L6-L75).
The selected ArchitectureTests runner owns discovery, selection, timing,
coverage and aggregate status. This library has no command or report reader.

```text
runner selects case ID -> case.execute(Inputs { checkout, git })
    checkout fact -> Git grep in invoking checkout -> observation
    theory row    -> private repository -> clean and violating Git states
                   -> cleanup -> observation
```

## Calling contract

Supply the resolved absolute checkout and a trusted absolute Git executable
outside the inspected checkout. Select Git before changing directories. Use a
trusted process environment and system temporary root outside the checkout.
The fact uses the supplied checkout and inherited Git environment, including
the selected index. The four theory cases each initialize a new repository.
Their commands clear [parent repository, worktree, index, object and ref
locations](src/git.rs) while inheriting Git configuration selection and overrides.
This includes `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, `GIT_CONFIG_NOSYSTEM`
and command-scope configuration. Ignore rules affect the actual untracked
scan. Configuration, templates and hooks are trusted inputs.
The two candidate source strings are inert bytes.

Select by `Case::test_id` from `CASES`. Time each call to `case.execute(inputs)`
separately. The five identities include the quoted state in the theory display
name. Preserve every observed identity, reject missing, duplicate or unexpected
IDs and count distinct methods within the selected assembly. The full set has
five IDs and two methods. Continue after each failed case. `evaluate(inputs)`
runs the same five cases when per-case timing is unnecessary.

Only `Passed` satisfies a selected row. A rejected checkout scan uses
`FailureKind::AssertTrueWithMessage` and preserves decoded stdout, including
empty or whitespace-only text. Other assertions use `FailureKind::Assertion`.
A native Git start failure returns `LaunchFailed` with the full exception
message. Count it as an executed failure and forward the message unchanged.
Preflight and fixture I/O errors remain `Error`. A timeout returns `Skipped`
with the original hang-guard prefix. The ordinary fact and theory treat that
exception as a failure. Check outcomes directly even without a report.

## Process and verification boundaries

Git supplies working tree, index, ignore, pathspec, binary-file and line
witness facts. Each command inherits stdin. The two output pipes have
independent inclusive 1,048,576-byte limits and share one 300-second deadline.
An overflowing stream fails the operation before a blocked writer can turn it
into a timeout. On failure the adapter signals its own process group and reaps
the leader. A detached session lies outside this group. Cleanup retries transient
directory removal errors up to 40 attempts and preserves an earlier failure.
The adapter does not sweep other invocations' scratch directories.

Verus checks the compiled policy functions for scan arguments, initial step,
state transitions, exit precedence, assertion kind, launch failure classification,
message preservation, exact witness search and stream bounds.
The runner, Git, path resolution, process control, timestamps, filesystem,
UTF-8 replacement, message rendering and invocation of the steps remain
outside the proof. Rust tests use mocks for executable boundaries. The
production library is independent of the file-only architecture policy.
Reverting this crate and its registrations leaves the installed runner intact.

The process contract follows [BoundedProcessRunner](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/StrataLint.Runtime/BoundedProcessRunner.cs),
[TestProcessRunner](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/TestSupport/StrataLint.ProcessTestSupport/TestProcessRunner.cs#L51-L70)
and [TestDirectoryCleanup](https://github.com/the-omega-institute/trureturing-tools/blob/372fa6de8bc85967fceddb2be5e3226894c80fa1/tools/TestSupport/StrataLint.TestSupport/TestScratchRoot.cs#L20-L50).
The byte search adapts the verified matcher in
[architecture-policy](../architecture-policy/src/policy.rs).
See [NOTICE](NOTICE) and [LICENSE](LICENSE).
