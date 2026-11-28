"""Verify all original Free Agents in the Press Box and a purchase beyond the old art set."""

import argparse
import csv
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

from native_buy_round import (
    GAME_SIZE, build, capture_when, check_display, close, launch, position, require, wait_for, xdotool,
)
from native_game_two import activate, file_digest, manager, observe
from native_market import (
    GOLD, PAPER, SIZES, annotation, capture_client, card_boxes, client_bounds, move,
)
from native_signing import center, choose_demotion, press, secondary_offer_faces


def review_args(page):
    return "--review-market", str(page)


def read_offer(request, slot, print_record):
    initial = observe(request)
    component = f"inspect-slot-{slot}"
    control = next((row for row in initial["table"]["controls"] if row["component"] == component), None)
    identity, name, cost = (print_record[key] for key in ("identity", "name", "price"))
    require(control and control["on_screen"] and control["label"] == f"Inspect {name}, ${cost}",
            f"{identity} must be reachable at its printed price in slot {slot}")
    request("point", "pointed", revision=initial["revision"], component=component)
    inspected = observe(request)
    offer = inspected["observation"]["offers"][slot - 1]
    reading = inspected["table"]["market_inspection"]
    require(offer["player"]["card"]["identity"] == identity and offer["cost"] == int(cost)
            and reading and reading["slot"] == slot and reading["name"] == name
            and [symbol["mark"] for symbol in reading["symbols"]] == print_record["marks"].split()
            and inspected["observation"] == initial["observation"], f"{identity} inspection differs from its print")
    return offer["player"]["card"]


def review_manager(executable, assets, page, evidence, prints):
    save = evidence / "manager.json"
    with (evidence / "manager.jsonl").open("w") as transcript, manager(
        executable, save, assets, evidence, transcript, "sf", args=review_args(page),
    ) as request:
        activate(request, "sf", [], save, "choice", "buy-first-sf")
        before = save.read_bytes()
        cards = [read_offer(request, slot, row) for slot, row in enumerate(prints, 1)]
        require(len({card["instance"] for card in cards}) == 6 and save.read_bytes() == before,
                "Inspection must preserve all six physical offers and the committed decision")
    return save


def finish_review(executable, assets, evidence, starting_save, replacement, refill):
    save = evidence / "finished.json"
    shutil.copyfile(starting_save, save)
    args = review_args(2)
    with (evidence / "finish.jsonl").open("w") as trace, manager(
        executable, save, assets, evidence, trace, "sf", args=args,
    ) as sf, manager(executable, save, assets, evidence, trace, "ny", args=args) as ny:
        pending = observe(sf)
        require(pending["observation"]["offers"] == observe(ny)["observation"]["offers"],
                "Both restored seats must see the same six offers after the refill")
        card = read_offer(sf, 4, refill)
        require(card == replacement, "Reopening must preserve the physical refill")
        eligible = pending["observation"]["decision"]["eligible"]
        choose_demotion(sf, "sf", save, eligible[0])
        activate(sf, "sf", [], save, "choice", "pass")
        activate(ny, "ny", [], save, "choice", "pass")
        for request in (sf, ny):
            view = observe(request)["observation"]
            require(view["decision"] is None and view.get("next_game") is None
                    and [club["active"] for club in view["rosters"]] == [15, 15],
                    "Market review must end with legal rosters and no field-play control")
            read_offer(request, 4, refill)
    return save


def normalized(image):
    return image.convert("RGB").resize((36, 50), Image.Resampling.BILINEAR)


def assert_face(image, box, fronts, identity, scale):
    left, top, right, bottom = box
    inset = round(3 * scale)
    actual = normalized(image.crop((left + inset, top + inset, right - inset, bottom - inset)))
    difference, closest = min(
        (sum(ImageStat.Stat(ImageChops.difference(actual, expected)).mean) / 3, identity)
        for identity, expected in fronts.items()
    )
    require(closest == identity and difference < 18,
            f"Expected native face {identity}, closest is {closest} (difference {difference:.1f})")


def review_window(executable, assets, page, save, evidence, size, prints, fronts, refill):
    width, height = size
    scale = min(width / 1080, height / 720)
    with launch(executable, save, assets, evidence / "desktop.log", seat="sf", origin=(0, 0),
                args=review_args(page)) as (game, window, _):
        xdotool("windowsize", "--sync", window, width, height)
        bounds = (0, 0, width, height)
        wait_for(lambda: client_bounds(window) == bounds, f"a {width} × {height} X11 client")
        move(window, (width - 5, height - 5))

        def frame():
            return capture_client(bounds)

        def market_frame():
            image = frame()
            boxes = card_boxes(image)
            return (image, boxes) if boxes else None

        rest, boxes = wait_for(market_frame, "six native offer faces")
        rest.save(evidence / "six-offers.png")
        before = save.read_bytes()
        for box, printed in zip(boxes, prints, strict=True):
            assert_face(rest, box, fronts, printed["identity"], scale)
            move(window, center(box))

            def opened():
                image = frame()
                left, top, right, _ = box
                return image if (image.getpixel(((left + right) // 2, top)) == GOLD
                                 and annotation(image, box, scale, PAPER)) else None

            wait_for(opened, f"native inspection of {printed['identity']}").save(
                evidence / f"{printed['identity']}.png")
        require(save.read_bytes() == before, "Native inspection committed a choice")

        if page == 2:
            chosen_index = 3  # FA-070 costs $5 against SF's $6.
            box = boxes[chosen_index]
            move(window, center(box))
            action = wait_for(lambda: annotation(frame(), box, scale, GOLD, action=True),
                              "Derek Belanger's Sign control")
            lineup = position(save)["clubs"][0]["lineup"]
            row = position(save)["row"]
            press(window, action)
            wait_for(lambda: save.read_bytes() != before, "the native signing to commit")
            signed = position(save)
            replacement = signed["row"][chosen_index]
            require(signed["clubs"][0]["lineup"] == lineup + [row[chosen_index]]
                    and signed["row"][:chosen_index] == row[:chosen_index]
                    and signed["row"][chosen_index + 1:] == row[chosen_index + 1:]
                    and replacement["identity"] == "FA-073"
                    and signed["balances"] == [1, 7] and len(signed["free_agent_deck"]) == 53,
                    "Belanger's signing must take $5 and refill only slot four with Dave Trout")
            move(window, (width - 5, height - 5))

            def refill_frame():
                image = frame()
                offers = secondary_offer_faces(image)
                return (image, offers) if offers else None

            image, offers = wait_for(refill_frame, "the six replenished offers during demotion")
            assert_face(image, offers[chosen_index], fronts, refill["identity"], scale)
            image.save(evidence / "same-slot-refill.png")
        close(game, window)
    if page == 2 and size == GAME_SIZE:
        finished = finish_review(executable, assets, evidence, save, replacement, refill)
        with launch(executable, finished, assets, evidence / "finished-desktop.log", seat="sf",
                    origin=(0, 0), args=review_args(page)) as (game, window, bounds):
            image = capture_when(bounds, evidence / "buying-complete.png", card_boxes)
            assert_face(image, card_boxes(image)[3], fronts, refill["identity"], scale)
            close(game, window)


def refuse_invalid_collections(executable, assets, evidence, last_face):
    with tempfile.TemporaryDirectory(dir=evidence, prefix="admission-") as tmp:
        scratch = Path(tmp)
        bad = scratch / "assets"
        shutil.copytree(assets, bad)
        save = scratch / "refused.json"
        common_back = "images/card-backs/backurl-omruwvLU2jpg.jpg"
        for path, missing, diagnostic, options in (
            (last_face, True, "FA-120", ()),
            (last_face, False, "FA-120", review_args(1)),
            (common_back, False, common_back, ()),
            ("SHA256SUMS", False, "differs from the audited card collections", review_args(1)),
        ):
            target = bad / path
            original = target.read_bytes()
            if missing:
                target.unlink()
            else:
                target.write_bytes(original + b"changed")
            run = subprocess.run([executable, "--assets", bad, "--save", save, *options],
                                 capture_output=True, text=True, timeout=30)
            require(run.returncode == 1 and diagnostic in run.stderr and not save.exists(),
                    f"Changed or missing {path} must be refused before creating a save: {run.stderr}")
            label = "missing" if missing else "changed"
            (evidence / f"{target.name}.{label}.log").write_text(run.stderr)
            target.write_bytes(original)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path, required=True)
    parser.add_argument("--printed-audit", type=Path, required=True)
    parser.add_argument("--provenance", type=Path, required=True)
    parser.add_argument("--smoke", action="store_true", help="Review page 2 through the end of buying")
    parser.add_argument("--executable", type=Path, help="Use a specific built executable")
    args = parser.parse_args()
    with args.printed_audit.open(newline="") as source:
        prints = list(csv.DictReader(source))
    assets = args.assets.resolve()
    provenance = json.loads(args.provenance.read_text())
    require([row["identity"] for row in prints] == [f"FA-{id:03}" for id in range(61, 121)],
            "The printed audit must cover FA-061 through FA-120 in order")
    fronts = {}
    for row in prints:
        identity = row["identity"]
        recorded = provenance[identity]
        face = assets / recorded["face"]
        require(file_digest(face) == recorded["sha256"], f"The audit's front digest differs for {identity}")
        with Image.open(face) as source:
            fronts[identity] = normalized(source)

    evidence = Path(tempfile.mkdtemp(prefix="baseball-full-market."))
    print(f"Full market evidence in {evidence}", flush=True)
    review_sizes = (SIZES[0], GAME_SIZE) if args.smoke else SIZES
    check_display("scripts/native-buy-round --full-market", review_sizes[-1])
    executable = args.executable.resolve() if args.executable else build()
    inputs = [Path(executable), assets / "SHA256SUMS", args.printed_audit, args.provenance]
    digests = [file_digest(path) for path in inputs]
    if not args.smoke:
        refuse_invalid_collections(executable, assets, evidence, provenance["FA-120"]["face"])
    pages = (2,) if args.smoke else range(1, 11)
    for page in pages:
        group = evidence / f"page-{page}"
        group.mkdir()
        row = prints[(page - 1) * 6:page * 6]
        ready = review_manager(executable, assets, page, group, row)
        sizes = (*review_sizes, GAME_SIZE) if page == 2 and not args.smoke else review_sizes
        for size in sizes:
            case = group / f"{size[0]}x{size[1]}"
            case.mkdir()
            save = case / "series.json"
            shutil.copyfile(ready, save)
            review_window(executable, assets, page, save, case, size, row, fronts, prints[12])
    require([file_digest(path) for path in inputs] == digests, "An audited input changed during the replay")
    (evidence / "inputs.sha256").write_text("".join(f"{digest}  {path}\n"
                                                  for path, digest in zip(inputs, digests, strict=True)))
    if args.smoke:
        print("Verified six page-2 offers, the same-slot refill, and the completed Buy Round.")
    else:
        print("Verified 60 Press Box faces, names and prices, same-slot refill, and collection refusals.")


if __name__ == "__main__":
    main()
