# Build-host file transfer

Use this command to send a brief to a Lean worktree or retrieve a Git bundle on a machine holding the GitHub credentials. It needs `nyxid` with an authorized SSH service and `timeout` or `gtimeout` on the local machine. The remote Unix host needs `mktemp`, `shasum`, `base64`, `tr`, `wc`, `cut` and normal shell file utilities.

```sh
export OP_SSH_SERVICE="$service"
export OP_SSH_PRINCIPAL="$principal"
trureturing-operator-transfer push brief.md /absolute/worktree/brief.md
trureturing-operator-transfer pull /absolute/worktree/changes.bundle changes.bundle
```

Pass literal paths. Use an absolute remote path for reproducible results. A successful transfer replaces the destination. Upload requires a nonempty file. The legacy service and principal defaults are `omega-m3-ssh` and `mstudio1`. Set the two variables to the authorized service and identity for the current build host.

`OP_TRANSFER_CHUNK` selects 1 to 6000 base64 bytes per command. The defaults are 5000 for upload and 6000 for download. Each command has a 60-second limit. The transfer compares SHA-256 before committing the received file. A mismatch, incomplete chunk or missing source leaves the previous destination intact. Interrupted connections can leave a staging directory. After a lost commit acknowledgement, check the destination digest before retrying.

The command exits zero with `PUSH_OK` or `PULL_OK` and the digest on success. Verus verifies chunk bounds, forward progress and the acceptance predicate. SSH execution, filesystem behavior and digest computation are checked at runtime.
