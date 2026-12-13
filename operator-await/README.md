# Historical operator completion

An operator recovering an existing trureturing job can have a Make log path or an SSHX flight identifier and attempt. The adapter waits for the corresponding receipt using native Linux or macOS filesystem events. For a newly issued job, the host already supplies its completion notification.

```sh
trureturing-operator-await make "$logfile"
trureturing-operator-await seat "$flight" "$attempt"
```

For Make, the command prints the last log line beginning with `EXIT=`. For a legacy seat it reads `$TMPDIR/consensus-rnd/sshx/$flight/attempt-$attempt/result.json` and prints the available reason code from its sibling `status.json`. An omitted attempt selects attempt 1. The command exits 0 when the record is available, including when it describes a failed job. The original host or runner supplies the job’s actual verdict.

`AWAIT_DEADLINE` sets the timeout in seconds and defaults to 5400. A deadline of zero checks an already published receipt immediately. The process exits 124 when the receipt is missing at the deadline, 1 for a missing argument and 2 for an unknown operation. A clock, filesystem events and the original record contents are external inputs to the verified decision in `src/policy.rs`.
