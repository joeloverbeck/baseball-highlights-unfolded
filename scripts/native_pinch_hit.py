"""Compare the Dugout rail through both manager seats and ordinary desktop clicks."""

import argparse
from contextlib import ExitStack
from functools import partial
import json
from pathlib import Path
import tempfile

from native_buy_round import GAME_SIZE, build, capture_when, check_display, click, launch, require, wait_for, xdotool
from native_game_one import (GOLD, PANEL, POINTED, SIZES, STARTUP_TIMEOUT, TITLE, OpeningDesk, activate, names,
                             read_piles)
from native_game_two import file_digest, manager, observe
from native_glove import FOCUS, GOLD as CONTROL_GOLD, design_point, focus
from native_market import client_bounds, move

PAPER = (248, 238, 217)
CHOICES = {"play-normally", "pinch-hit-on-deck", "pinch-hit-lineup"}


def deal_opener(executable, assets, evidence):
    save = evidence / "opener.json"
    with (evidence / "opener-seats.jsonl").open("w") as trace, ExitStack() as exits:
        sf, ny = (exits.enter_context(manager(executable, save, assets, evidence, trace, seat,
                                               args=("--seed", "0") if seat == "sf" else (),
                                               game_one=True)) for seat in ("sf", "ny"))
        for request, identity in ((sf, "ST-002"), (ny, "ST-046")):
            activate(request, "component", f"inspect-{identity}")
            activate(request, "choice", f"set-on-deck-{identity}")
    return save.read_bytes()


def manager_choice(executable, assets, evidence, pending, seat, outgoing, choice):
    save = evidence / "managers.json"
    save.write_bytes(pending)
    index = ("sf", "ny").index(seat)
    other = ("ny", "sf")[index]
    with (evidence / "seats.jsonl").open("w") as trace, ExitStack() as exits:
        actor, observer = (exits.enter_context(manager(executable, save, assets, evidence, trace,
                                                      seat, game_one=True)) for seat in (seat, other))
        before = observe(actor)
        watching = observe(observer)
        own = before["observation"]["rosters"][index]
        reserved = own["on_deck"]
        outgoing = next(card for card in own["hand"] if card["identity"] == outgoing)
        hidden = "ST-059" if seat == "ny" else "ST-010"
        for reply in (before, watching):
            # ST-009 is allowed to show ST-010's donor art without revealing the physical ST-010.
            require(f'"identity": "{hidden}"' not in json.dumps(reply),
                    "The top Lineup identity leaked before drawing")
        require("on_deck" not in watching["observation"]["rosters"][index],
                "The opponent can see the reserved player")
        activate(actor, "component", f"inspect-{outgoing['identity']}")
        entered = activate(actor, "component", "pinch-hit-options")
        require(entered["table"]["stadium"]["viewport"] == before["table"]["stadium"]["viewport"],
                "Opening the rail moved the live field")
        require(names(entered, "choice") == CHOICES, "The PH rail should compare three choices")
        require(observe(observer) == watching, "The other seat observed an uncommitted PH choice")
        for name, card in (("outgoing", outgoing), ("on-deck", reserved)):
            read = activate(actor, "component", f"inspect-pinch-{name}")
            require(read["table"]["pinch_hit_inspection"]["card"] == card,
                    f"Wrong exact face on the {name} rail")
        read_piles(actor, save, before["observation"], reserved)
        returned = activate(actor, "component", "inspect-pinch-outgoing")
        require(returned["table"]["pinch_hit_inspection"]["card"] == outgoing
                and returned["observation"] == before["observation"] and save.read_bytes() == pending,
                "Returning from an inspection lost the selected player or changed the save")
        after = activate(actor, "choice", choice)["observation"]
        club = after["rosters"][index]
        events = after["events"][len(before["observation"]["events"]):]
        if choice == "play-normally":
            require(club["in_play"][0]["card"] == outgoing and club["on_deck"] == reserved
                    and not club["dugout"], "Normal play changed either substitution source")
            require(after["field"]["threatened"][0]["hit"] == "home_run", "Normal play lost its home run")
        elif choice == "pinch-hit-on-deck":
            require(club["in_play"][0]["card"] == reserved and club["on_deck_count"] == 0
                    and club["lineup"] == own["lineup"], "The reserved card must come directly into play")
        else:
            require(club["in_play"][0]["card"]["identity"] == hidden
                    and club["lineup"] == own["lineup"] - 1 and club["on_deck"] == reserved,
                    "Blind PH must play the top of the Lineup and keep the reserve")
        if choice != "play-normally":
            require(club["dugout"][0]["card"] == outgoing and events[0]["event"] == "pinch_hit"
                    and events[1]["event"] == "card_played", "The PH replacement did not resolve once")
        watched = observe(observer)["observation"]
        require(watched["field"] == after["field"] and watched["events"] == after["events"],
                "The waiting seat sees different public consequences after commitment")
        committed = save.read_bytes()
        with manager(executable, save, assets, evidence, trace, seat, game_one=True) as reopened:
            require(observe(reopened)["observation"] == after and save.read_bytes() == committed,
                    "Reopening changed the PH play or save bytes")
    return committed


def desktop_choice(executable, assets, evidence, size, pending, seat, choice, expected):
    save = evidence / "desktop.json"
    save.write_bytes(pending)
    with launch(executable, save, assets, evidence / "desktop.log", seat, title=TITLE,
                origin=(0, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT) as (_, window, _):
        bounds = (0, 0, *size)
        xdotool("windowsize", "--sync", window, *size)
        wait_for(lambda: client_bounds(window) == bounds, "pinch-hit client size")
        focus(window)
        if seat == "sf":
            # Points are already window pixels on the opening desk's regions.
            desk = OpeningDesk(size)
            at = lambda x, y: (x, y)
            hand, ready, options = desk.hand(442, 230), (desk.hand(349, 230), GOLD), desk.footer(970, 682)
            border = (*desk.pinch_rail(360, 225), *desk.pinch_rail(367, 255))
            face, help_at = desk.pinch_rail(696, 240), desk.pinch_rail(780, 533)
            on_deck_border = (*desk.pinch_rail(601, 225), *desk.pinch_rail(609, 255))
            hover_color = POINTED
            back, back_fill = desk.pinch_rail(939, 682), desk.pinch_rail(843, 681)
            action = desk.pinch_rail(454 if choice == "play-normally" else 696, 432)
        else:
            at = partial(design_point, size)
            hand, ready, options = (1480, 410), ((1539, 596), CONTROL_GOLD), (1565, 601)
            border, face, help_at, action = (1132, 505, 1140, 535), (1500, 531), (1700, 843), (1753, 744)
            on_deck_border, hover_color = (1383, 505, 1391, 535), CONTROL_GOLD
            back, back_fill = (1753, 1003), (1654, 1002)
        x, y = hand
        sample = (*at(x - 15, y - 15), *at(x + 15, y + 15))

        def hand_ready(image):
            return image.crop(sample).getcolors(50) is None

        capture_when(bounds, evidence / "hand.png", hand_ready)
        click(window, at(*hand))
        point, color = ready
        capture_when(bounds, evidence / "selected.png", lambda image: image.getpixel(at(*point)) == color)
        click(window, at(*options))

        outgoing_outline = (*at(*border[:2]), *at(*border[2:]))
        on_deck_outline = (*at(*on_deck_border[:2]), *at(*on_deck_border[2:]))

        def outline_has(image, outline, target):
            return any(color == target for _, color in image.crop(outline).getcolors())

        def rail_ready(image):
            return (outline_has(image, outgoing_outline, GOLD)
                    and image.getpixel(at(*back_fill)) == PANEL)

        def on_deck_help(image):
            # The outgoing card can already have the same tooltip paper under keyboard focus.
            return (outline_has(image, on_deck_outline, hover_color)
                    and not outline_has(image, outgoing_outline, FOCUS)
                    and image.getpixel(at(*help_at)) == PAPER)

        capture_when(bounds, evidence / "rail.png", rail_ready)
        xdotool("key", "--clearmodifiers", "Tab")
        keyboard = capture_when(bounds, evidence / "keyboard-focus.png",
                                lambda image: outline_has(image, outgoing_outline, FOCUS))
        require(not on_deck_help(keyboard), "The outgoing keyboard-focus frame passed the On Deck hover check")
        click(window, at(*back))
        if seat == "ny":
            # The pointer is away from the hand. Enter reads the face that Back restored to focus.
            capture_when(bounds, evidence / "returned-hand.png", hand_ready)
            xdotool("key", "--clearmodifiers", "Return")
        capture_when(bounds, evidence / "returned.png", lambda image: image.getpixel(at(*point)) == color)
        require(save.read_bytes() == pending, "Back to hand changed the committed position")
        click(window, at(*options))
        capture_when(bounds, evidence / "rail.png", rail_ready)
        move(window, at(*face))
        capture_when(bounds, evidence / "symbols.png", on_deck_help)
        require(save.read_bytes() == pending, "The desktop rail wrote the save before commitment")
        click(window, at(*action))
        wait_for(lambda: save.read_bytes() == expected, "desktop PH matches the manager save")


def replay_from(executable, assets, root, evidence, digests):
    recorded = tuple(line.split("  ", 1)[0] for line in (evidence / "inputs.sha256").read_text().splitlines())
    require(recorded == digests, "Replay evidence requires the binary and asset manifest used by the full PH run")
    pending = (evidence / "normal-play" / "managers.json").read_bytes()
    expected = (evidence / "pinch-hit-lineup" / "managers.json").read_bytes()
    require(expected != pending, "Replay evidence requires a committed NY Lineup choice")
    desktop_choice(executable, assets, root, SIZES[0], pending, "ny", "pinch-hit-lineup", expected)


def replay_all(executable, assets, root):
    opener = deal_opener(executable, assets, root)
    normal_dir = root / "normal-play"
    normal_dir.mkdir()
    response = manager_choice(executable, assets, normal_dir, opener, "sf", "ST-014", "play-normally")
    desktop_choice(executable, assets, normal_dir, SIZES[0], opener, "sf", "play-normally", response)
    for seat, outgoing, choice, pending in (("sf", "ST-014", "pinch-hit-on-deck", opener),
                                              ("ny", "ST-058", "pinch-hit-lineup", response)):
        branch = root / choice
        branch.mkdir()
        expected = manager_choice(executable, assets, branch, pending, seat, outgoing, choice)
        for size in SIZES:
            evidence = branch / f"{size[0]}x{size[1]}"
            evidence.mkdir()
            desktop_choice(executable, assets, evidence, size, pending, seat, choice, expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path)
    parser.add_argument("--executable", type=Path)
    parser.add_argument("--replay-from", type=Path, metavar="EVIDENCE",
                        help="Replay just NY's Lineup choice at 1080x720 using a full PH run's evidence")
    args = parser.parse_args()
    check_display("scripts/native-buy-round --pinch-hit", GAME_SIZE if args.replay_from else SIZES[-1])
    executable = str(args.executable.resolve()) if args.executable else build()
    root = Path(tempfile.mkdtemp(prefix="baseball-native-pinch-hit-"))
    print(f"Pinch-hit evidence {root}", flush=True)
    manifest = (args.assets or Path("local/issue-43/assets")) / "SHA256SUMS"
    executable_digest, manifest_digest = file_digest(executable), file_digest(manifest)
    (root / "inputs.sha256").write_text(f"{executable_digest}  {executable}\n{manifest_digest}  {manifest}\n")
    if args.replay_from:
        replay_from(executable, args.assets, root, args.replay_from, (executable_digest, manifest_digest))
    else:
        replay_all(executable, args.assets, root)
    require(file_digest(executable) == executable_digest and file_digest(manifest) == manifest_digest,
            "The executable and collection manifest must stay fixed throughout the PH replay")
    if args.replay_from:
        print("NY's 1080x720 replay verified On Deck hover and return to hand. The Lineup choice matched the manager save.")
    else:
        print("Normal play, On Deck and blind Lineup passed. Both desktop substitutions matched the manager saves.")


if __name__ == "__main__":
    main()
