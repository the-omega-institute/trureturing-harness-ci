# Research lane occupancy

Before dispatching a research seat, run `trureturing-lane-occupancy LANE_DIRECTORY`. The command takes one snapshot of the local process table and checks the physical directory passed to Codex through `exec -C`. A free directory exits 0. An occupied directory exits 1 and reports its process count and current Git branch. Bad arguments exit 64, a missing directory exits 65, and a process inspection error exits 70. The output keeps the historical dispatcher sentinels.

[Dispatch incident](https://github.com/the-omega-institute/trureturing/pull/4539) · [Original operator readings](https://github.com/the-omega-institute/trureturing/pull/7296)
