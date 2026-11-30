"""Verify the reviewed Buy Round in the ordinary Ubuntu window."""

import argparse
import ctypes as x11
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager

from PIL import ImageGrab

from build_game import build


TITLE = "Baseball Highlights / Expert Buy Round"
GAME_SIZE = (1280, 800)
# Purchase order and completion use the ordinary launch at 96 DPI.
SF_FIRST = (966, 641)
ROUND_HISTORY = (1160, 52)


@contextmanager
def report_wait(description):
    started = time.monotonic() if os.environ.get("BASEBALL_NATIVE_TIMINGS") == "1" else None
    try:
        yield
    finally:
        if started is not None:
            print(f"Waited {time.monotonic() - started:.3f} s for {description}", flush=True)


def wait_for(check, description, *, timeout=12):
    with report_wait(description):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            result = check()
            if result:
                return result
            time.sleep(0.15)
        raise RuntimeError(f"Timed out waiting for {description}")


def vulkan_adapter(log):
    output = log.read_text()
    adapter = re.search(r'AdapterInfo \{ name: "([^"]+)".*backend: Vulkan', output)
    if not adapter:
        raise RuntimeError(f"Game did not report a Vulkan adapter. See {log}")
    name = adapter[1]
    requested = os.environ.get("WGPU_ADAPTER_NAME")
    if requested and requested.casefold() not in name.casefold():
        raise RuntimeError(f"Requested {requested}, game used {name}. See {log}")
    return name


def xdotool(*args, check=True):
    return subprocess.run(
        ["xdotool", *map(str, args)], capture_output=True, text=True, check=check, timeout=5,
    )


def check_display(launcher, minimum=GAME_SIZE):
    display = os.environ.get("DISPLAY")
    if not display:
        raise RuntimeError(f"Launch through {launcher} to start the isolated display.")
    try:
        width, height = map(int, xdotool("getdisplaygeometry").stdout.split())
        ImageGrab.grab(bbox=(0, 0, 1, 1), xdisplay=display)
    except (OSError, subprocess.SubprocessError, RuntimeError, ValueError) as error:
        raise RuntimeError(f"Could not capture the X11 display for {launcher} ({display}): {error}") from error
    min_width, min_height = minimum
    if width < min_width or height < min_height:
        raise RuntimeError(
            f"{launcher} requires a display of at least {min_width}x{min_height}, "
            f"found {width}x{height} on {display}."
        )


def launch_args(args, game_one):
    if game_one or any(arg.startswith("--review-") for arg in args):
        return args
    return ("--review-buy-round", *args)


@contextmanager
def launch(executable, save, assets, log, seat=None, *, title=TITLE, args=(), origin=None,
           game_one=False, startup_timeout=12):
    command = [executable, "--save", str(save), *launch_args(args, game_one)]
    if seat:
        command += ["--seat", seat]
    if assets:
        command += ["--assets", str(assets)]
    env = os.environ.copy()
    env.pop("WAYLAND_DISPLAY", None)
    env["RUST_LOG"] = "info"
    with log.open("w") as output, subprocess.Popen(
        command, env=env, stdout=output, stderr=output,
    ) as game:
        def find_window():
            if game.poll() is not None:
                raise RuntimeError(f"Game exited with status {game.returncode}. See {log}")
            match = xdotool(
                "search", "--onlyvisible", "--all", "--pid", game.pid,
                "--name", f"^{title}$", check=False,
            )
            return match.stdout.strip() if match.returncode == 0 else None

        try:
            window = wait_for(find_window, f"the game window. See {log}", timeout=startup_timeout)
            print(f"Vulkan adapter ({log.stem}) {vulkan_adapter(log)}", flush=True)
            if origin is not None:
                xdotool("windowmove", "--sync", window, *origin)
            xdotool("windowraise", window, "windowfocus", "--sync", window)
            geometry = dict(
                line.split("=", 1)
                for line in xdotool("getwindowgeometry", "--shell", window).stdout.splitlines()
            )
            x, y, width, height = (int(geometry[key]) for key in ("X", "Y", "WIDTH", "HEIGHT"))
            if (width, height) != GAME_SIZE:
                raise RuntimeError(f"Expected the default 1280x800 window, found {width}x{height}")
            if origin is not None and (x, y) != origin:
                raise RuntimeError(f"Expected window {window} at {origin}, found {(x, y)}. See {log}")
            yield game, window, (x, y, x + width, y + height)
        finally:
            if game.poll() is None:
                game.terminate()
                try:
                    game.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    game.kill()
                    game.wait()


def click(window, point, button=1):
    # A new board ignores the pointer until it moves, so arrive from beside the target.
    x, y = point
    xdotool(
        "mousemove", "--window", window, x - 3, y - 3, "sleep", "0.1",
        "mousemove", "--window", window, x, y, "sleep", "0.15",
        "mousedown", button, "sleep", "0.2", "mouseup", button,
    )
    time.sleep(0.35)


class ClientMessage(x11.Structure):
    _fields_ = [
        ("type", x11.c_int), ("serial", x11.c_ulong), ("send_event", x11.c_int),
        ("display", x11.c_void_p), ("window", x11.c_ulong), ("atom", x11.c_ulong),
        ("format", x11.c_int), ("data", x11.c_long * 5),
    ]


class Event(x11.Union):
    _fields_ = [("client", ClientMessage), ("padding", x11.c_long * 24)]


def close(game, window):
    """Send the desktop close message to the verified window on this display."""
    native = x11.CDLL("libX11.so.6")
    native.XOpenDisplay.argtypes = [x11.c_char_p]
    native.XOpenDisplay.restype = x11.c_void_p
    native.XInternAtom.argtypes = [x11.c_void_p, x11.c_char_p, x11.c_int]
    native.XInternAtom.restype = x11.c_ulong
    native.XSendEvent.argtypes = [
        x11.c_void_p, x11.c_ulong, x11.c_int, x11.c_long, x11.POINTER(Event),
    ]
    native.XCloseDisplay.argtypes = [x11.c_void_p]
    display = native.XOpenDisplay(os.environ["DISPLAY"].encode())
    if not display:
        raise RuntimeError("Could not connect to the isolated X11 display")
    try:
        protocols = native.XInternAtom(display, b"WM_PROTOCOLS", 0)
        delete = native.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        message = ClientMessage(
            33, 0, 1, display, int(window), protocols, 32, (x11.c_long * 5)(delete),
        )
        if not native.XSendEvent(display, int(window), 0, 0, x11.byref(Event(client=message))):
            raise RuntimeError("Could not send the window close message")
    finally:
        native.XCloseDisplay(display)
    if game.wait(timeout=8):
        raise RuntimeError("Game did not exit successfully after the window close")


def capture_when(table, path, ready, *, settled=None, before=None):
    """Capture `table` once `ready(image)` holds.

    `ready` may instead map names to checks that must all hold, in order. A timeout
    then names the first check the last frame failed.

    A single grab can catch a frame still being drawn. Pass `settled=True`, or a
    box within the capture, to also require that region to match the previous grab.

    After an input, pass `before`, a frame grabbed just before it. The checks must
    fail on that frame, or a stale frame could pass them without showing the input.
    """
    checks = ready if isinstance(ready, dict) else {"ready": ready}
    if before is not None and all(check(before) for check in checks.values()):
        raise RuntimeError(f"The checks for {path} already held before the input, so they cannot show it")
    latest = None
    previous = None
    failed = None

    def frame():
        nonlocal latest, previous, failed
        latest = ImageGrab.grab(bbox=table, xdisplay=os.environ["DISPLAY"]).convert("RGB")
        if settled is not None:
            region = (latest if settled is True else latest.crop(settled)).tobytes()
            steady, previous = region == previous, region
            if not steady:
                failed = "settled"
                return None
        failed = next((name for name, check in checks.items() if not check(latest)), None)
        return None if failed else latest

    try:
        return wait_for(frame, f"the expected frame. See {path}")
    except RuntimeError as error:
        raise RuntimeError(f"{error} (last frame failed: {failed})") from None
    finally:
        if latest is not None:
            latest.save(path)


def capture(table, path):
    capture_when(table, path, lambda image: True)


def record(save):
    return json.loads(save.read_bytes())["payload"]


def position(save):
    return record(save)["position"]


def require(condition, description):
    if not condition:
        raise RuntimeError(description)


def smoke(executable, assets, evidence):
    from native_market import GOLD, PAPER, annotation, card_boxes
    from native_signing import center, demotion_action, finish_buttons, press, secondary_offers

    save = evidence / "series.json"
    scale = min(GAME_SIZE[0] / 1080, GAME_SIZE[1] / 720)

    def market_faces(table, name):
        frame = capture_when(table, evidence / f"{name}.png", card_boxes)
        return card_boxes(frame)

    def read_offer(window, table, face, name, color, *, action=False):
        press(window, center(face))
        frame = capture_when(table, evidence / f"{name}.png",
                             lambda image: annotation(image, face, scale, color, action=action))
        return annotation(frame, face, scale, color, action=action)

    def pending_faces(table, name):
        frame = capture_when(table, evidence / f"{name}.png",
                             lambda image: secondary_offers(image) and card_boxes(image))
        return card_boxes(frame)

    def demote_and_pass(window, table, seat, expected):
        face = pending_faces(table, f"{seat}-pending")[1]
        press(window, center(face))
        frame = capture_when(table, evidence / f"{seat}-demotion.png",
                             lambda image: demotion_action(image, face, scale))
        press(window, demotion_action(frame, face, scale))
        wait_for(lambda: position(save)["phase"] == "Shopping", f"{seat} to finish its demotion")
        club = position(save)["clubs"][0 if seat == "sf" else 1]
        require(club["minor_leagues"][-1]["identity"] == expected, "The selected card was not demoted")
        require(len(club["lineup"]) + len(club["in_play"]) == 15,
                f"{seat} did not return to 15 active players")
        frame = capture_when(table, evidence / f"{seat}-demoted.png",
                             lambda image: len(finish_buttons(image, scale)) == 2)
        press(window, finish_buttons(frame, scale)[0])

    with launch(executable, save, assets, evidence / "first.log") as (game, window, table):
        series = record(save)["series"]
        before = position(save)
        require(before["phase"] == "Order" and before["balances"] == [6, 7],
                "Expected an order decision with SF $6 and NY $7")
        capture_when(table, evidence / "opening.png",
                     lambda image: image.getpixel((SF_FIRST[0], SF_FIRST[1] - 13))[0] > 230)
        click(window, SF_FIRST)
        wait_for(lambda: position(save)["buyer"] == "san_francisco", "SF to buy first")
        offers = market_faces(table, "sf-opening")
        initial_bytes = save.read_bytes()
        read_offer(window, table, offers[1], "rizzuto", PAPER)
        sign_foxx = read_offer(window, table, offers[4], "foxx", GOLD, action=True)
        require(save.read_bytes() == initial_bytes, "Inspection changed the saved series")
        click(window, sign_foxx, button=3)
        require(save.read_bytes() == initial_bytes, "Secondary click changed the saved series")
        press(window, sign_foxx)
        wait_for(lambda: position(save)["phase"] == "Demotion", "Foxx to sign")
        after = position(save)
        require(after["balances"] == [2, 7] and after["row"][4]["identity"] == "FA-067",
                "Expected $2 and Mickey Maris in slot 5")
        require(after["clubs"][0]["lineup"][-1]["identity"] == "FA-065", "Foxx did not top SF's Lineup")
        pending_faces(table, "refill")
        pending_bytes = save.read_bytes()
        close(game, window)

    with launch(executable, save, assets, evidence / "resumed.log") as (game, window, table):
        require(save.read_bytes() == pending_bytes, "The resumed save differs from the pending demotion")
        require(record(save)["series"] == series, "Resumed a different series")
        demote_and_pass(window, table, "sf", "ST-004")
        wait_for(lambda: position(save)["buyer"] == "new_york", "NY to take over")
        close(game, window)

    with launch(executable, save, assets, evidence / "ny.log", seat="ny") as (game, window, table):
        offers = market_faces(table, "ny-opening")
        sign_maris = read_offer(window, table, offers[4], "maris", GOLD, action=True)
        press(window, sign_maris)
        wait_for(lambda: position(save)["phase"] == "Demotion", "Maris to sign")
        signed = position(save)
        require(signed["balances"] == [0, 0] and signed["row"][4]["identity"] == "FA-068",
                "NY must spend $7 and reveal Babe Bench in slot 5")
        require(signed["clubs"][1]["lineup"][-1]["identity"] == "FA-067",
                "Maris did not top NY's Lineup")
        demote_and_pass(window, table, "ny", "ST-056")
        wait_for(lambda: position(save)["phase"] == "Complete", "both managers to finish")
        complete = position(save)
        require(complete["balances"] == [0, 0], "Revenue carried forward")
        for club, expected in zip(complete["clubs"], ("ST-004", "ST-056")):
            require(not club["in_play"], "In Play cards remained after cleanup")
            require(len(club["dugout"]) == 5 and len(club["lineup"]) == 10,
                    "Expected five cards in the Dugout and ten in the Lineup")
            require([card["identity"] for card in club["minor_leagues"]] == [expected],
                    f"Expected only {expected} in the Minor Leagues")
        def completed_matchup(image):
            return image.getpixel((51, 208)) == (36, 60, 64)

        capture_when(table, evidence / "finished.png", completed_matchup)
        before_history = save.read_bytes()
        click(window, ROUND_HISTORY)
        capture_when(table, evidence / "history.png", lambda image: not completed_matchup(image))
        require(save.read_bytes() == before_history, "Opening history changed the saved series")
        close(game, window)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="Use scripts/native-buy-round --game-two to replay the opening on both interfaces.",
    )
    parser.add_argument("--assets", type=Path, help="Path to the audited owner-local collection")
    parser.add_argument("--executable", type=Path, help="Use a specific built executable")
    args = parser.parse_args()
    evidence = Path(tempfile.mkdtemp(prefix="baseball-native-buy-round."))
    print(f"Native Buy Round evidence in {evidence}", flush=True)
    try:
        check_display("scripts/native-buy-round")
        executable = args.executable.resolve() if args.executable else build()
        smoke(executable, args.assets, evidence)
    except (OSError, subprocess.SubprocessError, RuntimeError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    print("Native order, both signings and refills, restart, demotions and Dugout cleanup passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
