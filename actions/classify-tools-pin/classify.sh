#!/usr/bin/env bash
set -euo pipefail
export MISE_CEILING_PATHS="$GITHUB_ACTION_PATH"
export MISE_TRUSTED_CONFIG_PATHS="$GITHUB_ACTION_PATH/bootstrap"
export MISE_ACTIVATE_AGGRESSIVE=1
cd "$GITHUB_ACTION_PATH/bootstrap"
mise install http:trureturing-ci-check
exec mise exec http:trureturing-ci-check -- trureturing-ci-check current classify-tools-pin-action
