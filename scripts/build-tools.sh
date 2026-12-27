# shellcheck shell=sh
# Sourced by the scripts that run a tool from tools/: `. scripts/build-tools.sh;
# build_tools CHECKOUT` builds baseball-tools in CHECKOUT and sets `tools` to the binary
# Cargo reports. Run that binary directly, never under `cargo run`, so the game it
# starts inherits the caller's environment without Cargo's library path.
build_tools() {
    built=$(cargo build --locked --quiet --message-format=json-render-diagnostics \
        --manifest-path "$1/Cargo.toml" -p baseball-tools --bin baseball-tools)
    tools=$(printf '%s\n' "$built" |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    if [ ! -x "$tools" ]; then
        printf 'Cargo did not report the baseball-tools binary.\n' >&2
        exit 1
    fi
}
