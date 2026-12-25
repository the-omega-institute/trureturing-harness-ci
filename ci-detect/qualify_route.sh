#!/bin/sh
# Exercise the extracted release through the public command in a Git worktree.
set -eu

admission=$1
fixtures=$2
host=$3
mkdir "$host"
cd "$host"
git init --quiet
mkdir Meta
cp "$fixtures/filemap.toml" Meta/FILEMAP.toml
cp "$fixtures/domains.yaml" Meta/domains.yaml
cp "$fixtures/blueprint.yaml" blueprint.yaml
printf 'ignored.scribe.cs\n' > .gitignore
git add Meta .gitignore

observe() {
    case_name=$1
    expected=$2
    shift 2
    actual=0
    "$admission" route "$@" > "$case_name.stdout" 2> "$case_name.stderr" || actual=$?
    printf '%s\n' "$actual" > "$case_name.exit"
    test "$actual" -eq "$expected"
    if test "$expected" -eq 0; then
        test ! -s "$case_name.stderr"
    else
        test ! -s "$case_name.stdout"
    fi
}

observe blueprint-file 0 blueprint.yaml
cmp "$fixtures/blueprint.stdout" blueprint-file.stdout
observe formal-stdin 0 - < "$fixtures/formal.json"
cmp "$fixtures/formal.stdout" formal-stdin.stdout

lean=D5/S0/Carrier
blue=Blueprint/$lean
mkdir -p "$lean" "$blue/Nested"
number=0
while test "$number" -lt 95; do
    touch "$lean/Unit$number.lean" "$blue/Unit$number.scribe.cs" "$blue/Unit$number.md"
    number=$((number + 1))
done
touch "$blue/Nested/Unit.scribe.cs" "$blue/ignored.scribe.cs" "$blue/deleted.scribe.cs"
git add "$blue/deleted.scribe.cs"
rm "$blue/deleted.scribe.cs"
observe room 0 - < "$fixtures/formal.json"
cmp "$fixtures/formal.stdout" room.stdout
touch "$blue/excess.scribe.cs"
observe mirror-full 2 - < "$fixtures/formal.json"
printf '%s\n' 'SL-003 route: bucket at capacity — 只裂不迁: Blueprint/D5/S0/Carrier projected occupancy 97 exceeds maximum 96; split only, choose a sibling bucket or a new bucket, or create a subdomain in this bucket. Same-stratum buckets: ArithmeticFunctions=0, Carrier=96' > expected.stderr
cmp expected.stderr mirror-full.stderr
rm "$blue/excess.scribe.cs"
touch "$blue/RouteManifestProbe.scribe.cs" "$lean/RouteManifestProbe.lean"
observe existing 0 - < "$fixtures/formal.json"
cmp "$fixtures/formal.stdout" existing.stdout

digest=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
printf '{"sha256":"%s"}\n' "$digest" > Meta/tools-release.json
observe missing-archive 2 - < "$fixtures/formal.json"
printf "INFRASTRUCTURE_FAILURE Could not find a part of the path '%s/build/tools-releases/%s.tar.gz'.\n" "$(pwd -P)" "$digest" > expected.stderr
cmp expected.stderr missing-archive.stderr
rm Meta/tools-release.json
observe retired 0 - < "$fixtures/formal.json"
cmp "$fixtures/formal.stdout" retired.stdout
