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
# shellcheck source=SCRIPTDIR/../../scripts/harness.sh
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

mkdir -p "$fixture/scripts" "$scratch/bin" "$scratch/other"
cp "$launcher" "$repo/scripts/harness.sh" "$fixture/scripts/"
printf -v real_harness_q '%q' "$harness"
printf -v override_file_q '%q' "$scratch/build-slot-args"
# The fixture has no Rust workspace. Wrap the real pinned executable built above: verify
# scripts/delivery-detached passes the expected thresholds to `build-slot`, then forward to
# the real pinned binary (defaulting to `--quiet-seconds 0` for fast cases unless the test
# writes per-case build-slot flags to `$scratch/build-slot-args`).
cat >"$scratch/bin/baseball-tools" <<EOF
#!/bin/bash
if [[ \${1:-} == build-slot ]]; then
    if [[ \${2:-} != --cargo-threshold-mib || \${3:-} != 512 || \${4:-} != --scope-threshold-mib || \${5:-} != 2048 || \${6:-} != -- ]]; then
        printf 'unexpected build-slot args: %s\n' "\$*" >&2
        exit 2
    fi
    shift 6
    if [[ -f $override_file_q ]]; then
        read -r -a extra_args < $override_file_q
        exec $real_harness_q build-slot "\${extra_args[@]}" -- "\$@"
    fi
    exec $real_harness_q build-slot --cargo-threshold-mib 512 --scope-threshold-mib 2048 --quiet-seconds 0 -- "\$@"
fi
exec $real_harness_q "\$@"
EOF
cat >"$scratch/bin/cargo" <<'EOF'
#!/bin/bash
printf '{"executable":"%s/baseball-tools"}\n' "$(dirname -- "$0")"
EOF
cat >"$fixture/scripts/check" <<'EOF'
#!/bin/bash
set -euo pipefail
if [[ $1 == --delivery && $2 == --base && $3 == hold ]]; then
    # Delay briefly on SIGTERM so systemd holds `deactivating` while --wait polls.
    trap 'sleep 1; exit 143' TERM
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
chmod +x "$scratch/bin/baseball-tools" "$scratch/bin/cargo" "$fixture/scripts/check"
export PATH="$scratch/bin:$PATH" BASEBALL_NATIVE_TIMINGS=1
unset CARGO_TARGET_DIR UNFOLDED_TABLETOP BUILD_SLOT_MIN_FREE_GIB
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
refuses "$scratch/record" 'must precede RECORD_DIR' --follow
refuses "$scratch/record" 'must precede RECORD_DIR' --wait
if output=$("$launcher" --follow --follow "$scratch/record" 2>&1); then
    fail 'duplicate --follow was accepted'
fi
[[ $output == *'--follow may be passed only once'* ]] || fail "unexpected duplicate --follow error: $output"
if output=$("$launcher" --follow --wait "$scratch/record" 2>&1); then
    fail '--follow --wait was accepted'
fi
[[ $output == *'cannot be combined'* ]] || fail "unexpected --follow --wait error: $output"
if output=$("$launcher" --wait 2>&1); then
    fail 'bare --wait was accepted'
fi
[[ $output == *'usage: scripts/delivery-detached --wait RECORD_DIR'* ]] || fail "unexpected bare --wait error: $output"
if output=$("$launcher" --wait "$scratch/other" extra 2>&1); then
    fail '--wait with extra args was accepted'
fi
[[ $output == *'usage: scripts/delivery-detached --wait RECORD_DIR'* ]] || fail "unexpected extra-arg --wait error: $output"
if output=$("$launcher" --wait "$scratch/missing-wait" 2>&1); then
    fail '--wait on missing record was accepted'
fi
[[ $output == *'does not exist and'* ]] || fail "unexpected missing --wait error: $output"
# Missing jq refuses --follow before launching any service and refuses --wait cleanly.
no_jq_bin=$scratch/no-jq-bin
mkdir -p "$no_jq_bin"
for cmd in bash dirname realpath basename tr git systemctl mkdir cat tail sed grep sleep; do
    cmd_path=$(command -v "$cmd")
    ln -s "$cmd_path" "$no_jq_bin/$cmd"
done
if output=$(PATH="$no_jq_bin" "$launcher" --follow "$scratch/no-jq-$tag" 2>&1); then
    fail '--follow succeeded without jq'
fi
[[ $output == *'jq is required'* ]] || fail "unexpected missing-jq --follow error: $output"
[[ ! -e $scratch/no-jq-$tag ]] || fail '--follow without jq created a record directory'
if output=$(PATH="$no_jq_bin" "$launcher" --wait "$scratch/other" 2>&1); then
    fail '--wait succeeded without jq'
fi
[[ $output == *'jq is required'* ]] || fail "unexpected missing-jq --wait error: $output"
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
# Even a stale UNFOLDED_TABLETOP pointing nowhere is ignored now that build-slot is pinned.
output=$(UNFOLDED_TABLETOP="$scratch/missing" "$launcher" "$finish_record" --reuse-evidence "$scratch/prior \$test.json" --verbose)
for expected in "$finish_unit.service" "run-$finish_unit.scope" "$finish_record" \
    'tail -F' 'systemctl --user stop' 'live working tree'; do
    [[ $output == *"$expected"* ]] || fail "launch output did not contain $expected"
done
finished() { jq -e '.status == "finished"' "$1/run.json" >/dev/null 2>&1; }
interrupted() { jq -e '.status == "interrupted"' "$1/run.json" >/dev/null 2>&1; }
await finished "$finish_record"
jq -e '.exit_code == 0 and (.source.before_sha256 | type == "string")
    and .source.before_sha256 == .source.after_sha256' "$finish_record/run.json" >/dev/null
jq -e '.verdict == "passed"' "$finish_record/delivery.json" >/dev/null
grep -qx "$(git rev-parse HEAD)" "$finish_record/check.log"
grep -Fq 'build-slot: queue ' "$finish_record/check.log"
printf 'PASS: generic service name, default base, forwarded args/env, and terminal records\n'

status_out=$("$harness" build-slot --status)
[[ $status_out == *'build-slot: quiet at this sample.'* || $status_out == *'build-slot: busy with '* ]] ||
    fail "unexpected build-slot --status slot line: $status_out"
[[ $status_out == *'build-slot: free disk:'* && $status_out == *'(minimum 20 GiB).'* ]] ||
    fail "unexpected build-slot --status disk line: $status_out"

# Pass the same valid delivery arguments so fixture scripts/check would exit 0 and create
# delivery.json if build-slot mistakenly admitted the run.
low_disk_record=$scratch/low-disk-$tag
BUILD_SLOT_MIN_FREE_GIB=999999999 "$launcher" "$low_disk_record" \
    --reuse-evidence "$scratch/prior \$test.json" --verbose >/dev/null
await finished "$low_disk_record"
jq -e '.exit_code == 1' "$low_disk_record/run.json" >/dev/null || fail 'low-disk refusal must exit 1'
grep -Fq 'build-slot: refusing build:' "$low_disk_record/check.log" || fail 'low-disk refusal log missing'
! grep -qx "$(git rev-parse HEAD)" "$low_disk_record/check.log" || fail 'inner command ran despite low-disk refusal'
[[ ! -e $low_disk_record/delivery.json ]] || fail 'delivery ran despite low-disk refusal'

bad_env_record=$scratch/bad-env-$tag
BUILD_SLOT_MIN_FREE_GIB=abc "$launcher" "$bad_env_record" \
    --reuse-evidence "$scratch/prior \$test.json" --verbose >/dev/null
await finished "$bad_env_record"
jq -e '.exit_code == 2' "$bad_env_record/run.json" >/dev/null || fail 'invalid BUILD_SLOT_MIN_FREE_GIB must exit 2'
grep -Fq 'invalid BUILD_SLOT_MIN_FREE_GIB' "$bad_env_record/check.log" || fail 'invalid env diagnostic missing'
! grep -qx "$(git rev-parse HEAD)" "$bad_env_record/check.log" || fail 'inner command ran despite invalid env'
[[ ! -e $bad_env_record/delivery.json ]] || fail 'delivery ran despite invalid BUILD_SLOT_MIN_FREE_GIB'

# Exercise a real non-zero quiet-window admission wait (1s sample, high thresholds for determinism).
printf '%s\n' '--cargo-threshold-mib 999999 --scope-threshold-mib 999999 --quiet-seconds 1 --poll-seconds 1' \
    >"$scratch/build-slot-args"
quiet_record=$scratch/quiet-$tag
"$launcher" "$quiet_record" --reuse-evidence "$scratch/prior \$test.json" --verbose >/dev/null
await finished "$quiet_record"
jq -e '.exit_code == 0' "$quiet_record/run.json" >/dev/null || fail 'quiet-window run must exit 0'
jq -e '.verdict == "passed"' "$quiet_record/delivery.json" >/dev/null || fail 'quiet-window delivery must pass'
grep -Fq 'build-slot: queue ' "$quiet_record/check.log" || fail 'quiet-window queue log missing'
rm -f -- "$scratch/build-slot-args"
printf 'PASS: sibling-free build-slot status, low-disk/bad-env refusals, and quiet-window admission\n'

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
wait_cmd=${output#*Wait for completion: }
wait_cmd=${wait_cmd%%$'\nThe run builds'*}
EXPECTED_DIR=$odd_record sh -c '
    eval "set -- $1"
    [ "$#" -eq 3 ] && [ "$1" = "scripts/delivery-detached" ] && [ "$2" = "--wait" ] && [ "$3" = "$EXPECTED_DIR" ]
' wait_cmd "$wait_cmd" || fail 'the printed wait command lost part of the path in /bin/sh'
printf 'PASS: record and copyable follow/wait commands preserve whitespace and quotes\n'

# Verify --follow waits for terminal completion on pass and non-zero failure, and --wait reads
# both an already-finished record and an interrupted active run.
follow_ok_record=$scratch/follow-ok-$tag
follow_out=$("$launcher" --follow "$follow_ok_record" --reuse-evidence "$scratch/prior \$test.json" --verbose)
for expected in 'Status: finished' 'Exit code: 0' 'Delivery verdict: passed' '--- tail of check.log ---'; do
    [[ $follow_out == *"$expected"* ]] || fail "--follow pass output missing '$expected': $follow_out"
done
! systemctl --user is-active --quiet "baseball-delivery-follow-ok-$tag.service" ||
    fail '--follow returned while its service was still active'

wait_done_out=$("$launcher" --wait "$follow_ok_record")
[[ $wait_done_out == *'Status: finished'* && $wait_done_out == *'Exit code: 0'* && $wait_done_out == *'Delivery verdict: passed'* ]] ||
    fail "--wait on completed record returned unexpected output: $wait_done_out"

wait_dot_out=$(cd -- "$follow_ok_record" && "$launcher" --wait .)
[[ $wait_dot_out == *"Service: baseball-delivery-follow-ok-$tag.service"* && $wait_dot_out == *'Status: finished'* ]] ||
    fail "--wait . derived wrong service or output: $wait_dot_out"

wait_odd_out=$("$launcher" --wait "$odd_record")
[[ $wait_odd_out == *'Status: finished'* && $wait_odd_out == *'Exit code: 0'* && $wait_odd_out == *'Delivery verdict: passed'* ]] ||
    fail "--wait on odd record path failed: $wait_odd_out"

follow_fail_record=$scratch/follow-fail-$tag
follow_fail_rc=0
follow_fail_out=$(BUILD_SLOT_MIN_FREE_GIB=abc "$launcher" --follow "$follow_fail_record" \
    --reuse-evidence "$scratch/prior \$test.json" --verbose 2>&1) || follow_fail_rc=$?
((follow_fail_rc == 2)) || fail "--follow on invalid BUILD_SLOT_MIN_FREE_GIB exited $follow_fail_rc (expected 2)"
[[ $follow_fail_out == *'Status: finished'* && $follow_fail_out == *'Exit code: 2'* ]] ||
    fail "--follow fail output missing status/exit: $follow_fail_out"
[[ $follow_fail_out != *'Delivery verdict:'* ]] || fail '--follow fail unexpectedly printed a delivery verdict'
printf 'PASS: --follow and --wait propagate exit status, verdict, and log tail\n'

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

# While run-$stop_unit.scope is active, verify build-slot detects the busy scope, defers
# starting the inner command, and exits cleanly as interrupted when stopped during queue wait.
printf '%s\n' '--cargo-threshold-mib 999999 --scope-threshold-mib 0 --quiet-seconds 1 --poll-seconds 1' \
    >"$scratch/build-slot-args"
busy_record=$scratch/busy-$tag
busy_service=baseball-delivery-busy-$tag.service
"$launcher" "$busy_record" --reuse-evidence "$scratch/prior \$test.json" --verbose >/dev/null
busy_waiting() { grep -q 'build-slot: waited .* for run-' "$busy_record/check.log" 2>/dev/null; }
await busy_waiting
[[ ! -e $busy_record/delivery.json ]] || fail 'busy delivery started despite active scope'
systemctl --user stop "$busy_service"
await interrupted "$busy_record"
[[ ! -e $busy_record/delivery.json ]] || fail 'busy delivery produced delivery.json after interrupt'
rm -f -- "$scratch/build-slot-args"
printf 'PASS: busy-scope deferral and queue-wait interrupt cleanup\n'

wait_stop_out=$scratch/wait-stop.out
"$launcher" --wait "$stop_record" >"$wait_stop_out" 2>&1 &
wait_pid=$!
# Let --wait enter its live poll loop before stopping the service (which holds
# `deactivating` for ~1s via SIGTERM trap so the deactivating-state path is exercised).
sleep 0.5
kill -0 "$wait_pid" 2>/dev/null || fail '--wait exited prematurely before service stop'
systemctl --user stop "$stop_unit.service"
wait_stop_rc=0
wait "$wait_pid" || wait_stop_rc=$?
((wait_stop_rc == 130)) || fail "--wait after stop exited $wait_stop_rc (expected 130)"
wait_stop_text=$(<"$wait_stop_out")
[[ $wait_stop_text == *'Status: interrupted'* ]] || fail "--wait after stop missed interrupted status: $wait_stop_text"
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
