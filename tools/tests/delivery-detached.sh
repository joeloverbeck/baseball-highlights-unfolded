#!/bin/bash
# Host probe. Use real systemd and the pinned recorder, with a temporary Git
# checkout and lightweight delivery commands. Requires jq and a user systemd bus.
set -euo pipefail

repo=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
launcher=$repo/scripts/delivery-detached

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

help=$("$launcher" --help) || fail 'launcher help did not run'
[[ $help == *'RECORD_DIR'* ]] || fail 'launcher help must name the required path'

systemctl --user show-environment >/dev/null
. "$repo/scripts/harness.sh"
build_harness "$repo"

scratch=$(mktemp -d)
tag=${scratch##*.}
fixture=$scratch/checkout
finish_unit=baseball-delivery-attempt-$tag
stop_unit=baseball-test-delivery-stop-$tag
cleanup() {
    # Every case keeps the scratch tag in its unit name, even after truncation.
    systemctl --user stop -- "baseball-*$tag*.service" "run-baseball-*$tag*.scope" 2>/dev/null || true
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

mkdir -p "$fixture/scripts" "$scratch/bin" "$scratch/shared/scripts" "$scratch/other"
cp "$launcher" "$repo/scripts/harness.sh" "$fixture/scripts/"
cp "$harness" "$scratch/bin/baseball-tools"
# The fixture has no Rust workspace. Return the real executable built above.
cat >"$scratch/bin/cargo" <<'EOF'
#!/bin/bash
printf '{"executable":"%s/baseball-tools"}\n' "$(dirname -- "$0")"
EOF
cat >"$scratch/shared/scripts/build-slot" <<'EOF'
#!/bin/bash
[[ $1 == -- ]] || exit 2
shift
exec "$@"
EOF
cat >"$fixture/scripts/check" <<'EOF'
#!/bin/bash
set -euo pipefail
if [[ $1 == --delivery && $2 == --base && $3 == hold ]]; then
    timeout 90 sleep 90 &
    child=$!
    printf 'child=%s\n' "$child"
    wait "$child"
    exit
fi
[[ $# == 7 && $1 == --delivery && $2 == --base && $3 == main ]]
[[ $4 == '--reuse-evidence='*'/prior $test.json' && $5 == --verbose ]]
[[ $6 == --record-evidence && ${BASEBALL_NATIVE_TIMINGS:-} == 1 ]]
[[ ! -v CARGO_TARGET_DIR ]]
printf '{"verdict":"passed"}\n' >"$7"
EOF
chmod +x "$scratch/bin/cargo" "$scratch/shared/scripts/build-slot" "$fixture/scripts/check"
export PATH="$scratch/bin:$PATH" UNFOLDED_TABLETOP="$scratch/shared" BASEBALL_NATIVE_TIMINGS=1
unset CARGO_TARGET_DIR
cd "$fixture"
git init -q
git add scripts
git -c user.name=Probe -c user.email=probe@example.invalid commit -qm fixture

refuses() {
    local record=$1 diagnostic=$2 output
    shift 2
    if output=$("$launcher" "$record" "$@" 2>&1); then
        fail "unexpected success for $diagnostic"
    fi
    [[ $output == *"$diagnostic"* ]] || fail "expected '$diagnostic', got: $output"
}

if "$launcher" >"$scratch/no-argument" 2>&1; then
    fail 'missing RECORD_DIR was accepted'
fi
grep -q 'RECORD_DIR is required' "$scratch/no-argument"
refuses "$scratch/missing/record" 'existing parent'
refuses "$scratch/other" 'already exists'
ln -s "$scratch/missing" "$scratch/dangling"
refuses "$scratch/dangling" 'already exists'
refuses "$fixture/record" 'must be ignored'
refuses "$scratch/record" 'unsupported delivery argument' --list
refuses "$scratch/record" 'unsupported delivery argument' --record-evidence=other
refuses "$scratch/record" 'unsupported delivery argument' --write-evidence other
UNFOLDED_TABLETOP="$scratch/missing" refuses "$scratch/record" 'build-slot is missing'
touch untracked
refuses "$scratch/record" 'working tree must be clean'
rm untracked
printf '# edited\n' >>scripts/check
refuses "$scratch/record" 'working tree must be clean'
git restore scripts/check
[[ ! -e $scratch/record && ! -e $fixture/record ]] || fail 'a refused run created a record'
printf 'PASS: precondition refusals\n'

await() {
    local attempt
    for ((attempt=0; attempt<100; attempt++)); do
        if "$@"; then return; fi
        sleep .1
    done
    fail "timed out waiting for $*"
}

finish_record=$scratch/attempt-$tag
output=$("$launcher" "$finish_record" --reuse-evidence "$scratch/prior \$test.json" --verbose)
for expected in "$finish_unit.service" "run-$finish_unit.scope" "$finish_record" \
    'tail -F' 'systemctl --user stop' 'live working tree'; do
    [[ $output == *"$expected"* ]] || fail "launch output did not contain $expected"
done
finished() { jq -e '.status == "finished"' "$1/run.json" >/dev/null 2>&1; }
await finished "$finish_record"
jq -e '.exit_code == 0 and (.source.before_sha256 | type == "string")
    and .source.before_sha256 == .source.after_sha256' "$finish_record/run.json" >/dev/null
jq -e '.verdict == "passed"' "$finish_record/delivery.json" >/dev/null
grep -qx "$(git rev-parse HEAD)" "$finish_record/check.log"
printf 'PASS: generic service name, default base, forwarded args/env, and terminal records\n'

printf -v filler '%0224d' 0
long_record=$scratch/baseball-$tag${filler}delivery
output=$("$launcher" "$long_record" --reuse-evidence "$scratch/prior \$test.json" --verbose)
await finished "$long_record"
long_service=$(sed -n 's/^Service: //p' <<<"$output")
[[ $long_service == baseball-*delivery*.service ]] ||
    fail 'truncating a long record name broke the checkout guard pattern'
printf 'PASS: a long basename keeps a guard-compatible service name\n'

odd_parent=$scratch/$'record\tparent\'\n'
mkdir -- "$odd_parent"
odd_record=$odd_parent/record-$tag$'\n'
output=$("$launcher" "$odd_record" --reuse-evidence "$scratch/prior \$test.json" --verbose)
await finished "$odd_record"
follow=${output#*Follow the check log: }
follow=${follow%%$'\nRead run.json'*}
EXPECTED_LOG=$odd_record/check.log sh -c '
    tail() { [ "$#" -eq 3 ] && [ "$3" = "$EXPECTED_LOG" ]; }
    eval "$1"
' follow "$follow" || fail 'the printed follow command lost part of the path in /bin/sh'
printf 'PASS: record and copyable follow command preserve whitespace and quotes\n'

stop_record=$scratch/$stop_unit
"$launcher" "$stop_record" --base hold
child_started() { grep -q '^child=[0-9][0-9]*$' "$stop_record/check.log" 2>/dev/null; }
await child_started
child=$(sed -n 's/^child=//p' "$stop_record/check.log")
pgid=$(ps -o pgid= -p "$child")
[[ ${pgid// /} == "$child" ]] || fail 'timeout did not lead its own process group'
systemctl --user is-active --quiet "$stop_unit.service"
systemctl --user is-active --quiet "run-$stop_unit.scope"
[[ $(systemctl --user show -p WorkingDirectory --value "$stop_unit.service") == "$fixture" ]]
[[ $(systemctl --user show -p MemoryMax --value "run-$stop_unit.scope") == 8589934592 ]]
refuses "$scratch/other/$stop_unit" 'service or scope is already active'
[[ ! -e $scratch/other/$stop_unit ]] || fail 'an active-name refusal created a record'
systemctl --user stop "$stop_unit.service"
child_stopped() {
    local state
    state=$(ps -o stat= -p "$child") || return 0
    [[ $state == Z* ]]
}
await child_stopped
if systemctl --user is-active --quiet "$stop_unit.service" "run-$stop_unit.scope"; then
    fail 'the service or scope remained active after stopping the service'
fi
printf 'PASS: named scope, active-name refusal, and one-command stop of process-group child\n'
