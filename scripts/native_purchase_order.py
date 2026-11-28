"""Check public purchase-order information and the only available actions."""

import argparse
from contextlib import ExitStack
from pathlib import Path
import tempfile

from PIL import ImageChops

from native_buy_round import (
    build, capture_when, check_display, click, launch, position, require, wait_for, xdotool,
)
from native_game_two import FIXTURE, manager, observe


CONTRIBUTORS = (
    ("SF", 6, (("Rookie Cyborg", 2), ("Rookie Natural", 2), ("Rookie Natural", 1),
               ("Rookie Robot", 1), ("Veteran Natural", 0), ("Veteran Robot", 0))),
    ("NY", 7, (("Rookie Natural", 1), ("Veteran Natural", 1), ("Veteran Cyborg", 1),
               ("Veteran Robot", 2), ("Veteran Natural", 0), ("Veteran Robot", 2))),
)


def exercise_seats(executable, assets, evidence, first):
    save = evidence / "series.json"
    save.write_bytes(FIXTURE.read_bytes())
    start = save.read_bytes()
    with ExitStack() as exits:
        transcript = exits.enter_context((evidence / "manager-transcript.jsonl").open("w"))
        seats = [exits.enter_context(manager(executable, save, assets, evidence, transcript, seat))
                 for seat in ("sf", "ny")]
        for seat, request in enumerate(seats):
            initial = observe(request)
            view = initial["observation"]
            require(view["acting_manager"] == "san_francisco", "SF earned the order choice")
            require(view["decision"] == ({"decision": "choose_order"} if seat == 0 else None),
                    "Only the chooser may change the order")
            order_choices = {control["choice"] for control in initial["table"]["controls"]
                             if (control["choice"] or "").startswith("buy-first-")}
            require(order_choices == ({"buy-first-sf", "buy-first-ny"} if seat == 0 else set()),
                    "The chooser must see both actions, and the observer sees neither")
            for club, revenue, roster in zip(CONTRIBUTORS, view["revenue"], view["rosters"]):
                abbreviation, total, ledger = club
                require(revenue["total"] == total, f"Wrong earned total for {abbreviation}")
                require(len(revenue["contributions"]) == len(ledger)
                        and len(roster["in_play"]) == len(ledger),
                        f"Expected all six contributions for {abbreviation}")
                for (name, amount), contribution, player in zip(
                    ledger, revenue["contributions"], roster["in_play"],
                ):
                    require(player["name"] == name and contribution == {
                        "card": player["card"], "amount": amount,
                    }, f"Incorrect public contribution for {name}")
            require(all(control["component"] is None
                        for control in initial["table"]["controls"]),
                    "Order information should not advertise inspection actions")
            require(save.read_bytes() == start, "Observing earnings changed the save")
        chooser = seats[0]
        chooser("activate", "activated", revision=observe(chooser)["revision"], choice=f"buy-first-{first}")
        buyer = {"sf": "san_francisco", "ny": "new_york"}[first]
        for request in seats:
            view = observe(request)["observation"]
            require(view["first_buyer"] == view["buyer"] == buyer,
                    "Both seats must see the selected first buyer")
            require(view["events"][-1] == {"event": "order_chosen", "chooser": "san_francisco", "first": buyer},
                    "Both seats must see who chose the first buyer")


def point(size, x, y):
    return round(size[0] * x), round(size[1] * y)


def order_ready(image, *, chooser):
    size = image.size
    ledger = image.getpixel(point(size, 0.028, 0.735)) == (36, 59, 64)
    offer = image.crop((*point(size, 0.305, 0.255), *point(size, 0.325, 0.285)))
    rendered_face = offer.getcolors(8) is None
    button_color = (245, 199, 122) if chooser else (26, 41, 33)
    buttons = all(image.getpixel(point(size, x, 0.78)) == button_color for x in (0.76, 0.92))
    return ledger and rendered_face and buttons


def exercise_native(executable, assets, evidence, size, first):
    save = evidence / "native.json"
    save.write_bytes(FIXTURE.read_bytes())
    before = save.read_bytes()
    with launch(executable, save, assets, evidence / "native.log", "sf", origin=(0, 0)) as (_, window, _):
        xdotool("windowsize", "--sync", window, *size)
        table = (0, 0, *size)
        sf_first = point(size, 0.76, 0.80)
        ny_first = point(size, 0.92, 0.80)

        def chooser_ready(image):
            return order_ready(image, chooser=True)

        initial = capture_when(table, evidence / "order.png", chooser_ready)
        for index, (x, y) in enumerate(((0.30, 0.30), (0.14, 0.605), (0.14, 0.657)), 1):
            click(window, point(size, x, y))
            passive = capture_when(table, evidence / f"passive-{index}.png", chooser_ready)
            require(ImageChops.difference(initial, passive).getbbox() is None,
                    "Hover or click changed the read-only buy-order page")
            require(save.read_bytes() == before, "Clicking order information changed the save")
        click(window, sf_first if first == "sf" else ny_first)
        buyer = {"sf": "san_francisco", "ny": "new_york"}[first]
        wait_for(lambda: position(save)["first_buyer"] == buyer, "the selected order to be saved")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path)
    parser.add_argument("--executable", type=Path)
    parser.add_argument("--seats-only", action="store_true")
    args = parser.parse_args()
    if not args.seats_only:
        check_display("scripts/native-buy-round --order", (3840, 2160))
    executable = args.executable.resolve() if args.executable else build()
    evidence = Path(tempfile.mkdtemp(prefix="baseball-purchase-order."))
    print(f"Evidence {evidence}", flush=True)
    for first, size in (("sf", (1080, 720)), ("ny", (3840, 2160))):
        run = evidence / first
        run.mkdir()
        exercise_seats(executable, args.assets, run, first)
        if not args.seats_only:
            exercise_native(executable, args.assets, run, size, first)
    print("Both manager seats accounted for all 12 contributions and saw either first buyer.")
    if not args.seats_only:
        print("Native X11 order information stayed passive and both first-buyer choices passed at 1080 × 720 and 3840 × 2160.")


if __name__ == "__main__":
    main()
