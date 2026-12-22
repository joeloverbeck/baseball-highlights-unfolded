# shellcheck shell=sh
# Sourced by every wrapper that runs the native smoke harness in tools/ (README,
# "Repository checks"): `. scripts/harness.sh; build_harness CHECKOUT`, then run
# "$harness" ROUTE under the wrapper's display and deadline.
#
# build_harness builds baseball-tools in CHECKOUT and sets `harness` to the binary
# Cargo reports. Wrappers run that binary directly, never under `cargo run`, so the
# game inherits the caller's environment as it did from the Python harness: Cargo's
# LD_LIBRARY_PATH delays the game's first frame and changes what a settled capture
# shows (#126). Wrappers build before their `timeout` starts, so the deadline
# measures only the run.
build_harness() {
    built=$(cargo build --locked --quiet --message-format=json-render-diagnostics \
        --manifest-path "$1/Cargo.toml" -p baseball-tools --bin baseball-tools)
    harness=$(printf '%s\n' "$built" |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    if [ ! -x "$harness" ]; then
        printf 'Cargo did not report the baseball-tools binary.\n' >&2
        exit 1
    fi
}

# Run the built harness on an isolated X11 screen under a deadline, with stdin
# closed so xvfb-run's `stty size` never stops on SIGTTIN in a backgrounded PTY.
run_xvfb() {
    deadline=$1
    size=$2
    shift 2
    exec timeout -k 5 "$deadline" xvfb-run -a -e /dev/stderr -s "-screen 0 ${size}x24 -dpi 96" \
        "$harness" "$@" </dev/null
}
