"""Exercise both runner decisions from genuine Expert deals through seats and desktop clicks."""

import argparse
from contextlib import ExitStack
from functools import partial
from pathlib import Path
import tempfile

from native_buy_round import build, capture_when, check_display, click, launch, require, wait_for, xdotool
from native_game_one import SIZES, TITLE, STARTUP_TIMEOUT, activate, names, read_piles
from native_game_two import file_digest, manager, observe, play
from native_glove import GOLD, PAPER, design_point, design_rect, focus
from native_market import client_bounds


def reach_decision(executable, assets, root, seed, transcript):
    save = root / "dealt.json"
    with ExitStack() as exits:
        sf, ny = (exits.enter_context(manager(executable, save, assets, root, transcript, seat,
                                              args=("--seed", str(seed)) if seat == "sf" else (),
                                              game_one=True)) for seat in ("sf", "ny"))
        for request in (sf, ny):
            activate(request, "choice", "keep-six")
        if seed == 2:
            play(partial(activate, ny), "ST-055")
            play(partial(activate, sf), "ST-013")
            activate(sf, "component", "glove-hit-box-1")
            activate(sf, "choice", "commit-glove-target")
            play(partial(activate, ny), "ST-053")
            play(partial(activate, sf), "ST-002")
            waiting = ny
        else:
            cards = {7: (10, 60, 4, 56), 11: (15, 52, 14, 47)}[seed]
            for request, serial in zip((sf, ny, sf, ny), cards):
                play(partial(activate, request), f"ST-{serial:03d}")
            waiting = sf
        observer = observe(waiting)
        require(observer["observation"]["decision"] is None and not names(observer, "choice")
                and not any(key.startswith("runner-base") for key in names(observer, "component")),
                "Observer has a runner target or commitment")
        read_piles(waiting, save, observer["observation"])
    return save.read_bytes()


def manager_result(executable, assets, root, seat, seed, pending, chosen, transcript):
    save = root / "manager.json"
    save.write_bytes(pending)
    with manager(executable, save, assets, root, transcript, seat, game_one=True) as request:
        before = observe(request)["observation"]
        base_count = 1 if seed == 2 else 2
        require(before["decision"]["eligible"] == [i < base_count for i in range(3)],
                "Reopen lost the occupied opposing bases")
        for step, base in enumerate((1, 1, *chosen)):
            preview = activate(request, "component", f"runner-base-{base}")
            require(preview["observation"] == before and save.read_bytes() == pending,
                    "Selecting or clearing a row changed live play")
            if seed == 11:
                rows = {key for key in names(preview, "component") if key.startswith("runner-base-")}
                expected_rows = {"runner-base-1", "runner-base-2"} if step == 1 else {f"runner-base-{base}"}
                require(rows == expected_rows, "Pick Off must enforce its limit and re-enable both cleared rows")
        read_piles(request, save, before)
        commit = next(c for c in observe(request)["table"]["controls"] if c["choice"] == "commit-runner-targets")
        label = ("Keep all runners", "Remove one runner", "Remove 2 runners")[len(chosen)]
        require(commit["label"] == label, "Inspection lost the selected runners")
        after = activate(request, "choice", "commit-runner-targets")["observation"]
        events = after["events"][len(before["events"]):]
        require([e["event"] for e in events] == ["runners_chosen", "hit_resolved", "threats_placed"]
                and [i for i, runner in enumerate(events[0]["removed"], 1) if runner] == list(chosen),
                "The selected bases must be removed before the pending hit")
    other = "ny" if seat == "sf" else "sf"
    with manager(executable, save, assets, root, transcript, other, game_one=True) as request:
        observer = observe(request)["observation"]
        require(observer["field"] == after["field"] and observer["events"] == after["events"],
                "Returning opponent sees different runner removals or hit settlement")
    return save.read_bytes()


def desktop_result(executable, assets, root, size, seat, pending, seed, chosen, expected):
    base_count = 1 if seed == 2 else 2
    save = root / "desktop.json"
    save.write_bytes(pending)
    with launch(executable, save, assets, root / "desktop.log", seat, title=TITLE,
                origin=(0, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT) as (_, window, _):
        xdotool("windowsize", "--sync", window, *size)
        bounds = (0, 0, *size)
        wait_for(lambda: client_bounds(window) == bounds, "runner decision client size")
        focus(window)
        selected = set()

        def check_rows(label):
            def visible(image):
                for base in range(1, base_count + 1):
                    point = design_point(size, 1840, 450 + 130 * (base_count - base))
                    if image.getpixel(point) != (GOLD if base in selected else PAPER):
                        return False
                return image.getpixel(design_point(size, 1150, 868)) == GOLD
            frame = capture_when(bounds, root / f"{label}.png", visible)
            require(save.read_bytes() == pending, "Desktop preview committed an action")
            return frame

        initial = check_rows("pending")
        # In the default Double Play client, focus the bottom (first-base)
        # row, then select it, tab to the footer and commit in one key burst.
        # The submission must reflect the toggle even before the next redraw.
        if size == SIZES[1] and seed == 7:
            require(chosen == (1,), "Keyboard route targets first base")
            for _ in range(2):
                xdotool("key", "--clearmodifiers", "shift+Tab", "sleep", "0.15")
            xdotool("key", "--clearmodifiers", "--delay", "1", "Return", "Tab", "Return")
            wait_for(lambda: save.read_bytes() == expected, "keyboard selection and commitment")
            return
        for step, base in enumerate((1, 1, *chosen)):
            click(window, design_point(size, 1510, 480 + 130 * (base_count - base)))
            selected.symmetric_difference_update({base})
            frame = check_rows(f"preview-{step}")
            if seed == 11 and step < 2:
                # Only the second-base caption changes when first is selected.
                # The Rust board test checks its exact wording.
                caption = design_rect(size, 1240, 437, 1866, 482)
                restored = frame.crop(caption).tobytes() == initial.crop(caption).tobytes()
                require(restored == (step == 1), "Second-base limit caption must change and restore")
                if step == 0:
                    click(window, design_point(size, 1510, 480))
                    check_rows("disabled-second-base")
        click(window, design_point(size, 1500, 880))
        wait_for(lambda: save.read_bytes() == expected, "desktop removal and hit settlement")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path)
    parser.add_argument("--executable", type=Path)
    parser.add_argument("--keyboard-only", action="store_true",
                        help="Run just the default-size Double Play keyboard commitment")
    args = parser.parse_args()
    check_display("scripts/native-buy-round --runner-targets", SIZES[1] if args.keyboard_only else SIZES[-1])
    executable = str(args.executable.resolve()) if args.executable else build()
    root = Path(tempfile.mkdtemp(prefix="baseball-native-runner-targets-"))
    print(f"Runner target evidence {root}", flush=True)
    manifest = (args.assets or Path("local/issue-43/assets")) / "SHA256SUMS"
    (root / "inputs.sha256").write_text(f"{file_digest(executable)}  {executable}\n{file_digest(manifest)}  {manifest}\n")
    minimum, default, maximized = SIZES
    keyboard_case = (default, (1,))
    routes = {7: ("ny", [keyboard_case])} if args.keyboard_only else {
        2: ("sf", [(minimum, (1,)), (default, ()), (maximized, (1,))]),
        7: ("ny", [(minimum, (1, 2)), keyboard_case, (maximized, ())]),
        11: ("ny", [(minimum, (2,))]),
    }
    for seed, (seat, cases) in routes.items():
        route = root / f"seed-{seed}"
        route.mkdir()
        with (route / "seats.jsonl").open("w") as transcript:
            pending = reach_decision(executable, args.assets, route, seed, transcript)
            for size, chosen in cases:
                case = route / f"{size[0]}x{size[1]}"
                case.mkdir()
                expected = manager_result(executable, args.assets, case, seat, seed, pending, chosen, transcript)
                desktop_result(executable, args.assets, case, size, seat, pending, seed, chosen, expected)
    if args.keyboard_only:
        print("Default-size Double Play keyboard commitment matched the manager save.")
    else:
        print("All runner-target replays passed, including the minimum-size Pick Off limit.")


if __name__ == "__main__":
    main()
