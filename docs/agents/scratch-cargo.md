# Cargo tests from a modified scratch checkout

A scratch copy of the same crate can overwrite the owning checkout’s cached test executable if both builds share output. From the scratch checkout, allocate a fresh output directory once per investigation.

```sh
probe_output=$(mktemp -d "${TMPDIR:-/tmp}/baseball-cargo.XXXXXXXX")
```

Give Cargo both paths on each run. This example runs the tabletop playback tests.

```sh
CARGO_BUILD_BUILD_DIR="$probe_output/build" \
  cargo test --target-dir "$probe_output/target" --locked \
  --bin baseball-highlights-unfolded tabletop::play_motion
```

Reuse those paths for the failing case and its control. The command-line flag isolates final artifacts, and the environment setting overrides a separately configured intermediate build directory. Run the baseline from the owning checkout with its usual Cargo settings.
