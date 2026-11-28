"""Exercise the Expert opening through the normal desktop and both manager seats."""

import argparse
from contextlib import ExitStack
from dataclasses import dataclass
from pathlib import Path
import tempfile

from native_buy_round import build, capture_when, check_display, click, close, launch, position, require, wait_for, xdotool
from native_game_two import file_digest, manager, observe
from native_market import client_bounds


TITLE = "Baseball Highlights / Expert Game 1"
SIZES = ((1080, 720), (1280, 800), (3840, 2160))
CREAM = (247, 232, 204)
GOLD = (245, 199, 122)


@dataclass(frozen=True)
class OpeningReplay:
    initial_position: dict
    initial: bytes
    pending_digest: str
    opener_digest: str


def names(reply, kind):
    return {control[kind] for control in reply["table"]["controls"] if control[kind] is not None}


def activate(request, kind, name):
    reply = observe(request)
    control = next((item for item in reply["table"]["controls"] if item[kind] == name), None)
    require(control is not None and control["on_screen"], f"Cannot reach {name}")
    request("activate", "activated", revision=reply["revision"], **{kind: name})
    return observe(request)


def check_private(reply, index):
    view = reply["observation"]
    own = view["rosters"][index]
    other = view["rosters"][1 - index]
    own_faces = {f"inspect-{card['identity']}" for card in own["hand"]}
    other_serials = range(46, 61) if index == 0 else range(1, 16)
    other_faces = {f"inspect-ST-{serial:03d}" for serial in other_serials}
    controls = names(reply, "component")
    require(len(own_faces) == 6 and own_faces <= controls, "Six private faces must be inspectable")
    require("hand" not in other and "on_deck" not in other and not (other_faces & controls),
            "The opposing hand and On Deck face must stay private")


def read_piles(request, save, view, reserved=None):
    before = file_digest(save)
    for seat, team in (("sf", "san_francisco"), ("ny", "new_york")):
        inspected = activate(request, "component", f"inspect-{seat}-dugout")
        require(inspected["table"]["dugout_inspection"] == {"seat": team, "players": []},
                "Both public Dugouts should open empty")
        activate(request, "component", "close-inspection")
    market = activate(request, "component", "inspect-buy-row")
    require(market["observation"]["offers"] == view["offers"] and not names(market, "choice"),
            "The Buy Row must show all six offers in a read-only inspection")
    for offer in view["offers"]:
        inspected = activate(request, "component", f"inspect-slot-{offer['slot']}")
        require(inspected["table"]["market_inspection"]["name"] == offer["player"]["name"]
                and not names(inspected, "choice"), "Read-only offer inspection must identify the face")
    activate(request, "component", "close-inspection")
    inspected = activate(request, "component", "inspect-on-deck")["table"]["on_deck_inspection"]
    require((inspected["card"] if inspected else None) == reserved,
            "My On Deck must expose only the viewing manager's reserved face")
    returned = activate(request, "component", "close-inspection")
    require(returned["observation"] == view and file_digest(save) == before,
            "Read-only inspections must retain the exact pending position")


def replay_managers(executable, assets, root, seed, reserve_index):
    save = root / "managers.json"
    seats = ("sf", "ny")
    other_index = 1 - reserve_index
    with (root / "seats.jsonl").open("w") as transcript:
        def open_seat(exits, index, seeded=False):
            return exits.enter_context(manager(
                executable, save, assets, root, transcript, seats[index],
                args=("--seed", str(seed)) if seeded else (), game_one=True,
            ))

        with ExitStack() as exits:
            requests = [open_seat(exits, i, seeded=i == 0) for i in range(2)]
            initial_position = position(save)
            initial = save.read_bytes()
            replies = [observe(request) for request in requests]
            views = [reply["observation"] for reply in replies]
            for i, reply in enumerate(replies):
                check_private(reply, i)
                read_piles(requests[i], save, views[i])
            card = views[reserve_index]["rosters"][reserve_index]["hand"][2]
            exact = card["identity"]
            inspected = activate(requests[reserve_index], "component", f"inspect-{exact}")
            require(inspected["table"]["hand_inspection"]["card"] == card,
                    "The Player ticket must inspect the physical player")
            activate(requests[reserve_index], "choice", f"set-on-deck-{exact}")
            pending_digest = file_digest(save)
            pending_replies = [observe(request) for request in requests]
            for i, reply in enumerate(pending_replies):
                check_private(reply, i)
                view = reply["observation"]
                require(view["rosters"][reserve_index]["on_deck_count"] == 1,
                        "Both managers should see the public On Deck count")
                read_piles(requests[i], save, view, card if i == reserve_index else None)
            pending_views = [reply["observation"] for reply in pending_replies]

        with ExitStack() as exits:
            requests = [open_seat(exits, i) for i in range(2)]
            require([observe(request)["observation"] for request in requests] == pending_views,
                    "Reopen must reproduce both views during setup")
            activate(requests[other_index], "choice", "keep-six")
            visitor = "san_francisco" if views[0]["standing"]["home"] == "new_york" else "new_york"
            for i, request in enumerate(requests):
                reply = observe(request)
                check_private(reply, i)
                require(reply["observation"]["acting_manager"] == visitor
                        and "opening_setup" not in reply["observation"]
                        and not names(reply, "choice"), "Visitor must own the opener after setup")

    return OpeningReplay(initial_position, initial, pending_digest, file_digest(save))


def check_fresh_desktop(executable, assets, root, expected):
    save = root / "fresh-desktop.json"
    with launch(executable, save, assets, root / "fresh-desktop.log", "sf", title=TITLE,
                args=("--seed", "0"), origin=(0, 0), game_one=True) as (game, window, _):
        require(position(save) == expected.initial_position, "Normal launch must create the seeded deal")
        close(game, window)


def replay_desktop(executable, assets, root, size, visitor_index, reserve_index, expected):
    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(expected.initial)
    width, height = size
    seats = ("sf", "ny")
    scale = min(width / 1920, height / 1080)
    offset = ((width - 1920 * scale) / 2, (height - 1080 * scale) / 2)

    def point(x, y):
        return tuple(round(origin + coordinate * scale) for origin, coordinate in zip(offset, (x, y)))

    def open_seat(index, label):
        return launch(executable, save, assets, root / f"{label}.log", seats[index],
                      title=TITLE, origin=(0, 0), game_one=True)

    def resize(window):
        xdotool("windowsize", "--sync", window, *size)
        bounds = (0, 0, width, height)
        wait_for(lambda: client_bounds(window) == bounds, f"{size} opening client")
        return bounds

    def capture(bounds, name, x, y, color):
        target = point(x, y)
        return capture_when(bounds, root / f"{name}.png",
                            lambda image: image.getpixel(target) == color)

    with open_seat(reserve_index, "reserve") as (game, window, _):
        bounds = resize(window)
        require(save.read_bytes() == expected.initial, "Opening must preserve the exact starting record")
        capture(bounds, "opening", 1420, 917, CREAM)
        before = file_digest(save)
        click(window, point(147, 965))
        click(window, point(1190, 343))
        capture(bounds, "buy-row", 1140, 530, CREAM)
        click(window, point(1180, 959))
        for x, name in ((402, "sf-dugout"), (681, "ny-dugout")):
            click(window, point(x, 964))
            capture(bounds, name, 1140, 941, CREAM)
            click(window, point(1190, 960))
        require(file_digest(save) == before, "Public desktop inspections changed the save")
        click(window, point(1438, 345))
        capture(bounds, "player-ticket", 1440, 835, GOLD)
        if size == SIZES[0]:
            xdotool("key", "--clearmodifiers", "Tab", "Return")
        else:
            click(window, point(1482, 850))
        wait_for(lambda: file_digest(save) == expected.pending_digest, "the exact reserved card and replacement")
        close(game, window)

    with open_seat(reserve_index, "reserved-reopened") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "reserved-hand-reopened", 46, 955, CREAM)
        click(window, point(942, 965))
        capture(bounds, "my-on-deck", 1140, 530, CREAM)
        require(file_digest(save) == expected.pending_digest, "My On Deck inspection changed the pending save")
        close(game, window)

    with open_seat(1 - reserve_index, "keep-reopened") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "other-manager-reopened", 1420, 917, CREAM)
        click(window, point(942, 965))
        capture(bounds, "other-on-deck-empty", 1140, 941, CREAM)
        click(window, point(1190, 960))
        click(window, point(1482, 938))
        wait_for(lambda: file_digest(save) == expected.opener_digest, "the exact Visitor opener")
        close(game, window)

    with open_seat(visitor_index, "visitor") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "visitor-opener", 46, 955, CREAM)
        close(game, window)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path)
    parser.add_argument("--executable", type=Path)
    args = parser.parse_args()
    check_display("scripts/native-buy-round --game-one", SIZES[-1])
    executable = str(args.executable.resolve()) if args.executable else build()
    root = Path(tempfile.mkdtemp(prefix="baseball-native-game-one-"))
    print(f"Game one evidence {root}", flush=True)
    manifest = (args.assets or Path("local/issue-43/assets")) / "SHA256SUMS"
    executable_digest = file_digest(executable)
    manifest_digest = file_digest(manifest)
    (root / "inputs.sha256").write_text(
        f"{executable_digest}  {executable}\n{manifest_digest}  {manifest}\n"
    )
    traces = {}
    for seed, reserving in ((0, 1), (2, 0)):
        route = root / f"seed-{seed}"
        route.mkdir()
        traces[seed] = replay_managers(executable, args.assets, route, seed, reserving)
    check_fresh_desktop(executable, args.assets, root, traces[0])
    for size, seed, visitor in zip(SIZES, (0, 2, 2), (0, 1, 1)):
        replay_desktop(executable, args.assets, root / f"{size[0]}x{size[1]}", size, visitor, 1 - visitor, traces[seed])
    require(file_digest(executable) == executable_digest and file_digest(manifest) == manifest_digest,
            "The executable and collection manifest must stay fixed throughout the replay")
    print("Both manager seats and the minimum, default and maximized desktop clients agreed.")


if __name__ == "__main__":
    main()
