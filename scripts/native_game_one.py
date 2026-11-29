"""Exercise the Expert deal and regulation through the desktop and both manager seats."""

import argparse
from contextlib import ExitStack
from dataclasses import dataclass
from functools import partial
import json
from pathlib import Path
import tempfile

from native_buy_round import build, capture_when, check_display, click, close, launch, position, require, wait_for, xdotool
from native_game_two import activate as trace_click, file_digest, manager, observe, play
from native_glove import capture_review, choice_point, no_choices, pawn_at, selection_is
from native_market import client_bounds, move
from native_stadium import BOARD, action_span, check_park, faces_visible, geometry


TITLE = "Baseball Highlights / Expert Game 1"
SIZES = ((1080, 720), (1280, 800), (3840, 2160))
STARTUP_TIMEOUT = 30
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
                view = reply["observation"]
                acting = view["seat"] == visitor
                require(view["acting_manager"] == visitor and "opening_setup" not in view
                        and "hand" not in view["rosters"][1 - i]
                        and bool(view["decision"]) == acting
                        and not names(reply, "choice"), "Visitor must own the opener after setup")
                if acting:
                    require(view["decision"]["decision"] == "play_card"
                            and len(view["decision"]["hand"]) == 6,
                            "The Visitor must be able to play from the dealt six")
                require({"inspect-buy-row", "inspect-on-deck", "inspect-sf-dugout", "inspect-ny-dugout"}
                        <= names(reply, "component"), "Both seats need read-only inspections at the opener")

    return OpeningReplay(initial_position, initial, pending_digest, file_digest(save))


def opening_point(size, x, y):
    width, height = size
    scale = min(width / 1080, height / 720)
    return (round((width - 1080 * scale) / 2 + x * scale),
            round((height - 720 * scale) / 2 + y * scale))


def check_fresh_desktop(executable, assets, root):
    save = root / "fresh-desktop.json"
    log = root / "fresh-desktop.log"
    with launch(executable, save, assets, log, "sf", title=TITLE,
                args=("--seed", "0"), origin=(0, 0), game_one=True,
                startup_timeout=STARTUP_TIMEOUT) as (game, window, bounds):
        def opening_rendered(image):
            if (status := game.poll()) is not None:
                raise RuntimeError(f"Game exited with status {status}. See {log}")
            return (image.getpixel(opening_point(image.size, 42, 537)) == PANEL
                    and image.getpixel(opening_point(image.size, 713, 669)) == DISABLED)

        capture_when(bounds, root / "fresh-desktop.png", opening_rendered)
        close(game, window)
    return position(save)


def replay_desktop(executable, assets, root, size, visitor_index, reserve_index, expected):
    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(expected.initial)
    width, height = size
    seats = ("sf", "ny")
    scale = min(width / 1080, height / 720)
    point = partial(opening_point, size)

    def open_seat(index, label):
        return launch(executable, save, assets, root / f"{label}.log", seats[index],
                      title=TITLE, origin=(0, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT)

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
        capture(bounds, "play-awaits-selection", 713, 669, DISABLED)
        close(game, window)


def regulation_managers(executable, assets, root, initial):
    save = root / "managers.json"
    save.write_bytes(initial)
    trace = []
    with ExitStack() as exits:
        transcript = exits.enter_context((root / "regulation.jsonl").open("w"))
        seats = ("sf", "ny")
        sessions = {seat: exits.enter_context(ExitStack()) for seat in seats}

        def open_seat(seat, evidence):
            return sessions[seat].enter_context(
                manager(executable, save, assets, evidence, transcript, seat, game_one=True)
            )

        def choose(seat, kind, name):
            return trace_click(requests[seat], seat, trace, save, kind, name)

        requests = {seat: open_seat(seat, root) for seat in seats}
        for request in requests.values():
            activate(request, "choice", "keep-six")
        opener = save.read_bytes()
        visitor = observe(requests["sf"])
        identity = "ST-002"
        activate(requests["sf"], "component", f"inspect-{identity}")
        read_piles(requests["sf"], save, visitor["observation"])
        require(f"play-{identity}" in names(observe(requests["sf"]), "choice"),
                "Returning from the opening desk must retain the Visitor's selected player")

        # Seed 0, both keep six. See tests/game_one.rs for the printed-rule expectations.
        sf = (2, 9, 15, 3, 14, 13)
        ny = (58, 46, 51, 52, 53, 60)
        for round_cards in zip(sf, ny):
            for seat, serial in zip(seats, round_cards):
                identity = f"ST-{serial:03d}"
                view = play(partial(choose, seat), identity)
                require(view["events"][-1]["event"] in ("threats_placed", "card_played"),
                        f"Expected a settled play or pending Glove for {identity}")
                if serial == 46:
                    before = save.read_bytes()
                    pending = observe(requests[seat])
                    observer = observe(requests["sf"])
                    require(pending["observation"]["field"] == observer["observation"]["field"]
                            and observer["observation"]["decision"] is None
                            and not ({"glove-hit-box-1", "glove-hit-box-2"} & names(observer, "component")),
                            "SF must observe the public field while NY chooses its Glove box")
                    sessions[seat].close()
                    reopened = root / "reopened-glove"
                    reopened.mkdir()
                    resumed = requests[seat] = open_seat(seat, reopened)
                    require(observe(resumed)["observation"] == pending["observation"]
                            and save.read_bytes() == before,
                            "The returning NY manager must have the same pending Glove")
                    for box in (1, 2):
                        preview = observe(resumed)
                        control = next(item for item in preview["table"]["controls"]
                                       if item["component"] == f"glove-hit-box-{box}")
                        require(f"box {box}." in control["label"],
                                "The identical printed hits need distinct box labels")
                        choose(seat, "component", f"glove-hit-box-{box}")
                        require(save.read_bytes() == before, "A Glove preview changed the live save")
                    choose(seat, "choice", "commit-glove-target")

        for request in requests.values():
            final = observe(request)
            view = final["observation"]
            require(view["acting_manager"] is None and view["decision"] is None
                    and all(r["hand_count"] == 0 and len(r["in_play"]) == 6 for r in view["rosters"])
                    and [diamond["score"] for diamond in view["field"]["diamonds"]] == [5, 2]
                    and [hit["hit"] for hit in view["field"]["threatened"]] == ["triple"]
                    and final["table"]["stadium"]["prompt"] == "Visitor Save pending",
                    "Both managers must stop at Home's unspent triple, SF 5 / NY 2")

    (root / "regulation-controls.json").write_text(json.dumps([vars(item) for item in trace], indent=2) + "\n")
    return opener, trace, save.read_bytes()


def regulation_desktop(executable, assets, root, size, replay):
    root.mkdir()
    opener, trace, expected = replay
    save = root / "desktop.json"
    save.write_bytes(opener)
    width, height = size
    scale, park, faces = geometry(size)
    opening_scale = min(width / 1080, height / 720)
    opening_offset = ((width - 1080 * opening_scale) / 2, (height - 720 * opening_scale) / 2)

    def opening_point(x, y):
        return tuple(round(origin + coordinate * opening_scale)
                     for origin, coordinate in zip(opening_offset, (x, y)))

    with ExitStack() as exits:
        def open_seat(seat, suffix=""):
            x = width + 32 if seat == "ny" and 2 * width + 32 <= 4096 else 0
            game, window, _ = exits.enter_context(launch(
                executable, save, assets, root / f"{seat}{suffix}.log", seat,
                title=TITLE, origin=(x, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT,
            ))
            bounds = (x, 0, x + width, height)
            xdotool("windowsize", "--sync", window, *size)
            wait_for(lambda: client_bounds(window) == bounds, f"actual {size} {seat} client")
            return game, window, bounds

        windows = {seat: open_seat(seat) for seat in ("sf", "ny")}
        face = None
        for step, entry in enumerate(trace, 1):
            if entry.name == "glove-hit-box-1":
                game, window, _ = windows["ny"]
                close(game, window)
                windows["ny"] = open_seat("ny", "-reopened-glove")
            _, window, bounds = windows[entry.seat]
            xdotool("windowraise", window, "windowfocus", "--sync", window)

            def picture(label, ready):
                return capture_when(bounds, root / f"{step:02}-{label}.png", ready)

            if entry.name.startswith("inspect-ST-"):
                identity = entry.name.removeprefix("inspect-")
                club = position(save)["clubs"][("sf", "ny").index(entry.seat)]
                hand = club["hand"]
                index = next(i for i, card in enumerate(hand) if card["identity"] == identity)
                if step == 1:
                    picture("visitor-opener", lambda image: image.getpixel(opening_point(42, 537)) == PANEL)
                    point = opening_point(442 + 233 * (index % 3), 230 if index < 3 else 498)
                else:
                    face = faces[index]
                    rendered = picture("hand", lambda image: faces_visible(image, faces[:len(hand)], scale)
                                       and image.getpixel(((park[0] + park[2]) // 2, park[3] + 2)) == BOARD)
                    check_park(rendered, park)
                    point = ((face[0] + face[2]) // 2, (face[1] + face[3]) // 2)
            elif entry.name.startswith("play-ST-"):
                if step == 2:
                    picture("visitor-play", lambda image: image.getpixel(opening_point(713, 669)) == GOLD)
                    point = opening_point(780, 682)
                else:
                    rendered = picture("play", lambda image: action_span(image, face, scale))
                    start, end = action_span(rendered, face, scale)
                    x = (face[0] + face[2]) // 2
                    move(window, (x, (face[3] + start) // 2))
                    point = (x, (start + end) // 2)
            elif entry.name.startswith("glove-hit-box-"):
                box = int(entry.name[-1])
                capture_review(bounds, root / f"{step:02}-before-box-{box}.png",
                               lambda image: selection_is(image, None if box == 1 else 1))
                point = choice_point(size, box)
            else:
                require(entry.name == "commit-glove-target", f"Unknown control {entry.name}")
                capture_review(bounds, root / f"{step:02}-use-glove.png", lambda image: selection_is(image, 2))
                point = choice_point(size, 2, commit=True)
            click(window, point)
            wait_for(lambda: file_digest(save) == entry.save_digest, f"{entry.seat} / {entry.label}")

        for seat, (_, window, bounds) in windows.items():
            xdotool("windowraise", window, "windowfocus", "--sync", window)
            capture_review(bounds, root / f"save-pending-{seat}.png",
                           lambda image: no_choices(image) and pawn_at(image, 1))
        require(save.read_bytes() == expected, "Desktop regulation replay differs from both manager seats")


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
    fresh_position = check_fresh_desktop(executable, args.assets, root)
    traces = {}
    for seed, reserving in ((0, 1), (2, 0)):
        route = root / f"seed-{seed}"
        route.mkdir()
        traces[seed] = replay_managers(executable, args.assets, route, seed, reserving)
        if seed == 0:
            require(fresh_position == traces[seed].initial_position,
                    "The fresh desktop deal must match the seed-0 manager position")
    regulation = root / "regulation"
    regulation.mkdir()
    replay = regulation_managers(executable, args.assets, regulation, traces[0].initial)
    for size in SIZES:
        regulation_desktop(executable, args.assets, regulation / f"{size[0]}x{size[1]}", size, replay)
    for size, seed, visitor in zip(SIZES, (0, 2, 2), (0, 1, 1)):
        replay_desktop(executable, args.assets, root / f"{size[0]}x{size[1]}", size, visitor, 1 - visitor, traces[seed])
    require(file_digest(executable) == executable_digest and file_digest(manifest) == manifest_digest,
            "The executable and collection manifest must stay fixed throughout the replay")
    print("Both manager seats and the minimum, default and maximized desktop clients agreed.")


if __name__ == "__main__":
    main()
