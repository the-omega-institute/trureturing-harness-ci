# In-flight Lean modules

Before assigning a mathematical research lane, run `trureturing-inflight-modules REPO [OUT_MODS]` with that checkout's current remote-tracking references. For every `origin/lane/math/*` branch the program asks Git for the D5 paths changed since the merge base with `origin/dev`. It prints the sorted, unique basenames of paths ending in `.lean`, dropping that suffix. A supplied output file is resolved from REPO. Git and the platform's sort utility are required. An unreadable repository, failed Git inspection or output error exits unsuccessfully.
