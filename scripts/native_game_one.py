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
PAPER = (248, 238, 217)
GOLD = (255, 197, 125)
DISABLED = (38, 58, 61)
PANEL = (23, 50, 56)
BACKGROUND = (16, 38, 43)
PRICE = (40, 67, 71)
POINTED = (167, 214, 201)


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
            reserve = requests[reserve_index]
            card = views[reserve_index]["rosters"][reserve_index]["hand"][2]
            exact = card["identity"]
            face = f"inspect-{exact}"
            choice = f"set-on-deck-{exact}"
            before = file_digest(save)
            first = observe(reserve)
            reserve("point", "pointed", revision=first["revision"], component=face)
            hovered = observe(reserve)
            require(hovered["table"]["hand_inspection"]["card"] == card
                    and choice not in names(hovered, "choice"),
                    "Hover must disclose the exact face without enabling Set On Deck")
            confirmed = activate(reserve, "component", face)
            require(choice in names(confirmed, "choice") and file_digest(save) == before,
                    "Selection must enable Set On Deck without committing it")
            other = views[reserve_index]["rosters"][reserve_index]["hand"][0]
            reserve("point", "pointed", revision=confirmed["revision"], component=f"inspect-{other['identity']}")
            hovered = observe(reserve)
            require(hovered["table"]["hand_inspection"]["card"] == other and choice in names(hovered, "choice"),
                    "The card being read must be independent of the selected player")
            read_piles(reserve, save, views[reserve_index])
            require(choice in names(observe(reserve), "choice"),
                    "Returning from an inspection must retain the selected player")
            activate(reserve, "choice", choice)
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
    scale = min(width / 1080, height / 720)
    offset = ((width - 1080 * scale) / 2, (height - 720 * scale) / 2)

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

    def move(window, x, y):
        xdotool("mousemove", "--window", window, *point(x, y), "sleep", "0.14")

    with open_seat(reserve_index, "reserve") as (game, window, _):
        bounds = resize(window)
        require(save.read_bytes() == expected.initial, "Opening must preserve the exact starting record")
        capture(bounds, "opening-disabled", 713, 669, DISABLED)
        before = file_digest(save)
        move(window, 441, 222)
        read = capture(bounds, "hover-without-selection", 305, 305, PAPER)
        require(read.getpixel(point(713, 669)) == DISABLED,
                "Hover must leave Set On Deck disabled")
        if size == SIZES[0]:
            # The first three Tab stops are the top three faces. Enter selects
            # the focused face, with the same pending revision as a click.
            for _ in range(3):
                xdotool("key", "--clearmodifiers", "Tab", "sleep", "0.14")
            xdotool("key", "--clearmodifiers", "Return")
        else:
            click(window, point(908, 228))
        selected = capture(bounds, "opening-selected", 713, 669, GOLD)
        require(selected.getpixel(point(815, 230)) == GOLD, "The chosen face needs a visible outline")
        move(window, 441, 222)
        read = capture(bounds, "selection-with-other-hover", 305, 305, PAPER)
        require(read.getpixel(point(815, 230)) == GOLD and read.getpixel(point(713, 669)) == GOLD,
                "Reading another card must leave the selection and footer action visible")
        move(window, 440, 659)
        capture(bounds, "selection-without-hover", 305, 305, BACKGROUND)

        click(window, point(94, 543))
        capture(bounds, "buy-row", 829, 95, PANEL)
        move(window, 672, 501)
        outline_start, outline_y = point(767, 386)
        price_left, _ = point(774, 386)

        def outline_pixels(image):
            return [x for x in range(outline_start, price_left)
                    if image.getpixel((x, outline_y)) == POINTED]

        market = capture_when(bounds, root / "lower-row-buy-help.png",
                              lambda image: image.getpixel(point(1052, 342)) == PAPER and outline_pixels(image))
        for badge_y in (111, 386):
            start, row = point(774, badge_y)
            end, _ = point(818, badge_y)
            pixels = [x for x in range(start, end) if market.getpixel((x, row)) == PRICE]
            require(pixels and end - max(pixels) - 1 >= round(12 * scale) - 1,
                    "The price badge must clear the deck panel and the lower-row tooltip")
        require(price_left - max(outline_pixels(market)) - 1 >= round(2 * scale) - 1,
                "The price badge must also clear the hovered face's outline")
        click(window, point(967, 681))
        capture(bounds, "after-market-selection", 713, 669, GOLD)
        for x, name in ((94, "sf-dugout"), (233, "ny-dugout")):
            click(window, point(x, 580))
            capture(bounds, name, 888, 669, PANEL)
            click(window, point(967, 681))
        require(file_digest(save) == before, "Selection and public inspections must keep the same save")
        click(window, point(779, 681))
        wait_for(lambda: file_digest(save) == expected.pending_digest, "the exact reserved card and replacement")
        close(game, window)

    with open_seat(reserve_index, "reserved-reopened") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "reserved-hand-reopened", 42, 537, PANEL)
        click(window, point(232, 543))
        capture(bounds, "my-on-deck", 888, 669, PANEL)
        require(file_digest(save) == expected.pending_digest, "My On Deck inspection changed the pending save")
        close(game, window)

    with open_seat(1 - reserve_index, "keep-reopened") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "other-manager-reopened", 713, 669, DISABLED)
        click(window, point(232, 543))
        observer = capture(bounds, "other-on-deck-empty", 888, 669, PANEL)
        require(observer.getpixel(point(470, 260)) == BACKGROUND, "An opponent's On Deck face must stay private")
        click(window, point(967, 681))
        click(window, point(967, 681))
        wait_for(lambda: file_digest(save) == expected.opener_digest, "the exact Visitor opener")
        close(game, window)

    with open_seat(visitor_index, "visitor") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "visitor-opener", 42, 537, PANEL)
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
