"""Open a seeded deal or a copy of a save in the ordinary desktop app and capture it.

For a one-off look at a position the named routes do not reach: each size gets a
settled full-window capture, a capture after each click, and with --crop header the
top 56 opening-design units, which hold no card faces. The source save is never
written; the app runs on a scratch copy and the copy must stay unchanged unless
--allow-change is given.
"""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

from build_game import build, source as build_source
from native_buy_round import capture_when, check_display, click, close, launch, require, wait_for, xdotool
from native_game_two import file_digest
from native_market import client_bounds

ANY_TITLE = "Baseball Highlights / .*"


def rendered(image):
    """A drawn frame has many colours; an unpainted client has a handful."""
    return image.getcolors(64) is None


def size(text):
    width, height = (int(value) for value in text.lower().split("x"))
    return width, height


def point(text):
    x, y = (int(value) for value in text.split(","))
    return x, y


def header(image):
    width, height = image.size
    scale = min(width / 1080, height / 720)
    top = round((height - 720 * scale) / 2)
    return image.crop((0, top, width, top + round(56 * scale)))


def open_and_capture(executable, assets, root, client, args):
    width, height = client
    root.mkdir()
    save = root / "scratch.json"
    launch_args = ()
    if args.save:
        shutil.copyfile(args.save, save)
    else:
        launch_args = ("--seed", str(args.seed))
    with launch(executable, save, assets, root / "desktop.log", args.seat, title=ANY_TITLE,
                origin=(0, 0), game_one=True, startup_timeout=30, args=launch_args) as (game, window, _):
        xdotool("windowsize", "--sync", window, width, height)
        bounds = (0, 0, width, height)
        wait_for(lambda: client_bounds(window) == bounds, f"actual {width} × {height} client")
        before = file_digest(save)
        shots = [capture_when(bounds, root / "step-0.png", rendered, settled=True)]
        for step, target in enumerate(args.click, 1):
            click(window, target)
            shots.append(capture_when(bounds, root / f"step-{step}.png", rendered, settled=True))
        close(game, window)
    if not args.allow_change:
        require(file_digest(save) == before, f"The clicks changed the scratch save in {root}")
    if args.crop == "header":
        for step, shot in enumerate(shots):
            header(shot).save(root / f"step-{step}-header.png")
    print(f"{width} × {height}: {len(shots)} captures in {root}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    start = parser.add_mutually_exclusive_group(required=True)
    start.add_argument("--seed", type=int, help="Deal a fresh Expert game one from this seed")
    start.add_argument("--save", type=Path, help="Open a scratch copy of this save")
    parser.add_argument("--size", type=size, action="append",
                        help="Client size such as 1080x720; repeat for several (default 1080x720)")
    parser.add_argument("--seat", choices=("sf", "ny"), default="sf")
    parser.add_argument("--click", type=point, action="append", default=[],
                        help="Client pixel X,Y to click after the first capture; repeatable, one --size only")
    parser.add_argument("--crop", choices=("header",), help="Also save the header strip of each capture")
    parser.add_argument("--allow-change", action="store_true", help="Let the clicks make a move")
    parser.add_argument("--assets", type=Path, help="The audited owner-local art collection")
    parser.add_argument("--executable", type=Path, help="An existing desktop build to use instead of building")
    args = parser.parse_args()
    sizes = args.size or [(1080, 720)]
    require(not args.click or len(sizes) == 1, "Client-pixel clicks need exactly one --size")
    check_display("scripts/native-capture", (max(1280, *(w for w, _ in sizes)), max(800, *(h for _, h in sizes))))

    if args.executable:
        source, origin = args.executable, f"supplied executable {args.executable.resolve()}"
    else:
        origin = build_source()
        source = build()
    root = Path(tempfile.mkdtemp(prefix="baseball-native-capture-"))
    print(f"Capture evidence {root}", flush=True)
    (root / "source.txt").write_text(origin + "\n")
    executable = str(root / "baseball-highlights-unfolded")
    subprocess.run(["cp", "--reflink=auto", "--preserve=mode", "--", source, executable], check=True)
    assets = (args.assets or Path("local/issue-43/assets")).resolve()
    for client in sizes:
        open_and_capture(executable, assets, root / f"{client[0]}x{client[1]}", client, args)


if __name__ == "__main__":
    main()
