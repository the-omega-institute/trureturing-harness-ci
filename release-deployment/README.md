# Release deployments

The protected Cache and Truth publishers in `the-omega-institute/trureturing` record the selected source on GitHub. Run the first command after pinning the source. Run the second in the finalizer with the caller's complete `needs` object in `RELEASE_JOBS`.

```sh
trureturing-release-deployment start
trureturing-release-deployment finish
```

Both commands require the runner's `gh`, an inherited `GH_TOKEN` with deployment write and Actions read access, and a lowercase 40-digit hexadecimal `RELEASE_SOURCE`. The source can differ from the workflow commit. The caller supplies the standard Actions variables `GITHUB_REPOSITORY`, `GITHUB_WORKFLOW`, `GITHUB_WORKFLOW_REF`, `GITHUB_REF_PROTECTED`, `GITHUB_REF`, `GITHUB_EVENT_NAME`, `GITHUB_RUN_ID`, `GITHUB_RUN_ATTEMPT` and `GITHUB_SERVER_URL`.

| Publisher on protected dev | Current events | Required job results |
| --- | --- | --- |
| Cache Release Publish | push, schedule, workflow_dispatch | pin, plan, prepare, coordinate, finish |
| DAG and truth release | workflow_run | pin, older-build, older-publish, build, publish |

Cache requires successful pin and finish. Its three intermediate jobs can succeed or skip. Truth requires successful pin, build and publish. When `pin.outputs.older` selects an older source, its build and publication must also succeed. Cancellation of a participating job takes precedence and records `error`. Other unsuccessful outcomes record `failure`.

The pin job writes `deployment_attempt` as the current `GITHUB_RUN_ATTEMPT` string before invoking start. Finish reads `pin.outputs.deployment_attempt` from `RELEASE_JOBS`. A matching marker requires rediscovery of the deployment. Even if all four lists miss it, finish exits 1 without creating another. An earlier marker permits creation for a downstream rerun. A missing or empty marker permits creation when start did not run. Nonempty markers must be canonical positive decimal strings no greater than the current attempt.

The writer reads all deployment pages before writing. One run has one source and observer generation, with at most one deployment per attempt. A repeated start leaves terminal statuses intact. After recording the current attempt, start reads tracked runs in GraphQL batches of 50. Historical recovery checks the actual completed workflow attempt. A missing deployment also requires a publication job assigned to a runner on that attempt. An attempt-specific error defers that attempt while the scan continues. A failed GraphQL batch, a rate limit or a failure to run the transport stops the scan. Deferred recovery warns once and leaves the current result intact.

The current operation has at most four rounds. A retry must fit strictly inside the 65-minute retry budget. Temporary transport and server failures back off for 1, 2 and 4 seconds. Rate limits use GitHub's retry and reset headers with 60, 120 and 240 second defaults. A nonzero gh exit with a recognized transport interruption remains retryable after a 2xx header, even with truncated JSON or UTF-8. Permanent HTTP errors take precedence. A successful gh exit requires a valid response. Once an allocation is known or its response is lost, retries can only rediscover that deployment before recording its status.

Exit 0 means the current deployment status was recorded or already satisfied the request. This includes recorded failures and cancellations. Exit 1 reports invalid invocation, rejected input, conflicting history or inability to record the current status. The command writes diagnostics to stderr.

`src/policy.rs` is the production Verus root. Parsing, GitHub responses, process execution, the clock and API effects remain outside its proofs. The packaged command test runs against a Rust substitute for `gh` in an isolated directory.

## Interrupted Release uploads

Only the hourly `release-assets` job in `ci-report-deployment.yml` uses this command. The job runs on protected `dev` in `the-omega-institute/trureturing`. It gives `gh` a `GH_TOKEN` with Actions read and contents write access. The tool checks the repository, server, ref, ref protection, schedule event, workflow ref and job name. The workflow selects the hourly schedule.

```sh
trureturing-release-deployment clear-stalled-uploads --apply
```

Each scan visits releases updated within a day and one of 24 historical partitions selected by the UTC hour. The tool considers a unique asset name with an unfinished `starter` upload by the Actions bot, no digest and no update in the last hour. A job still running since the upload began protects the reservation. Incomplete run or job listings stop the scan before any deletion.

After 120 seconds the tool checks that each parent release is mutable and the same reservation still exists. It deletes only by asset ID and requires a subsequent 404. Each confirmed removal emits one JSON line. Success exits 0 with release and reservation counts and `apply` set to true. Invalid input, a failed request or an unconfirmed removal exits 1 with a diagnostic on stderr. A later scheduled scan recomputes the inventory.
