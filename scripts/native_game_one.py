"""Exercise Expert game one through the desktop and both manager seats."""

import argparse
from contextlib import ExitStack
from dataclasses import dataclass
from functools import partial
import json
from pathlib import Path
import subprocess
import tempfile

from build_game import source as build_source
from native_buy_round import (
    GAME_SIZE, build, capture_when, check_display, click, close, launch, position, require, wait_for, xdotool,
)
from native_game_two import activate as trace_click, file_digest, manager, observe, play
from native_glove import (
    GOLD as SCOREBOOK_GOLD, PAPER as SCOREBOOK_PAPER, border_at, capture_review,
    check_save_projections, choice_point,
    design_point, no_choices, pawn_at, selection_is,
)
from native_market import client_bounds, move
from native_stadium import BOARD, action_span, check_park, faces_visible, geometry, harbor_rendered


TITLE = "Baseball Highlights / Expert Game 1"
SIZES = ((1080, 720), (1280, 800), (3840, 2160))
# The owner's maximized client and an aspect wider than it, for focused cases.
WIDE_SIZES = ((3756, 2074), (3440, 1440))
STARTUP_TIMEOUT = 30
PAPER = (248, 238, 217)
GOLD = (255, 197, 125)
DISABLED = (38, 58, 61)
PANEL = (23, 50, 56)
BACKGROUND = (16, 38, 43)
PRICE = (40, 67, 71)
# The opening header bar in src/tabletop/field/opening.rs.
HEADER = (12, 32, 36)
POINTED = (167, 214, 201)
SAVE_CHOICES = {"visitor-save-on-deck", "visitor-save-lineup", "decline-visitor-save"}
# The prompts both seats can see once the Visitor Save settles.
GAME_FINAL = "Game one final"
EXTRA_INNING = "Commit an extra-inning card"


@dataclass(frozen=True)
class SaveCase:
    source: str
    runs: tuple
    outcome: str
    # Whether the Save's source leaves a Glove target to choose before the outcome.
    glove: bool = False

    def __post_init__(self):
        require(self.outcome in (GAME_FINAL, EXTRA_INNING), f"No checks for the outcome {self.outcome!r}")

    @property
    def extra_inning(self):
        return self.outcome == EXTRA_INNING


# Every stage reads a case's expected outcome here: the manager seats, the desktop and the
# checkpoint replay. A tie opens the extra-inning pair (#50; docs/foundation/rules.md, RB 7–9).
SAVE_CASES = {
    "decline": SaveCase("decline-visitor-save", (5, 4), GAME_FINAL),
    "lineup": SaveCase("visitor-save-lineup", (5, 2), GAME_FINAL),
    "on-deck": SaveCase("visitor-save-on-deck", (5, 3), GAME_FINAL, glove=True),
    "tie": SaveCase("visitor-save-on-deck", (2, 2), EXTRA_INNING),
}
# Each seat's seed-61 extra-inning hand after the tied Save, and whether selecting the card
# offers Pinch hit. The manager stage checks both clubs keep a Lineup, so only the printed
# PH marker decides.
TIE_HANDS = {
    "sf": {"ST-009": False, "ST-015": False, "ST-013": False},
    "ny": {"ST-051": True, "ST-059": True, "ST-057": False},
}
LATE_EXTRA_CASES = ("recycle", "pinch-hit", "finish")
FINISH_PAIRS = ((12, 58), (14, 60), (13, 49), (9, 57), (8, 46), (1, 60), (15, 58))
TICKET_PAPER = (235, 214, 176)
SKIP_GOLD = (245, 199, 122)


@dataclass(frozen=True)
class OpeningReplay:
    initial_position: dict
    initial: bytes
    pending_digest: str
    opener_digest: str
    offers: list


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

    return OpeningReplay(initial_position, initial, pending_digest, file_digest(save), views[0]["offers"])


class OpeningDesk:
    """An independent reading of the selected opening desk (#92, D) in window pixels.

    Arguments are positions on the approved 1080 x 720 opening design. Each helper
    keeps a point in its own region as spare width goes to the park column. At
    1080 x 720 every helper returns the approved position.
    """

    def __init__(self, size):
        width, height = size
        self.scale = min(width / 1080, height / 720)
        self.top = (height - 720 * self.scale) / 2
        self.left = (width - 1080 * self.scale) / 2
        self.span = max(width / self.scale, 1080)
        face = (self.span - 19 - 40 - 18 - 584) / 640
        if face >= 0.95:
            self.face = min(face, 1)
            self.column = self.span - 77 - 640 * self.face
            park = min(self.column * 168 / 290, 630 - 108 - 153 - 14)
            self.readings_at = (19 + self.column - 280, 108 + park + 14, 280)
            self.help_top = 108 + park + 14
            gap = 40
        else:
            self.face = 1
            self.column = 290 + self.span - 1080
            self.readings_at = (18, 464, self.column + 4)
            self.help_top = 108 + min(self.column * 168 / 290, 199) + 19
            gap = 46
        self.cards_x = 19 + self.column + gap
        self.rail_left = self.cards_x - 16
        # Rail columns narrow beside a wide park; their faces keep the hand's size.
        self.rail_column = min(232, (self.span - 18 - self.rail_left + 10) / 3 - 10)

    def _at(self, x, y):
        return round(x * self.scale), round(self.top + y * self.scale)

    def symbol_help(self, x, below_top):
        """A point on top-row symbol help, `below_top` units under its upper edge."""
        return self._at(x, self.help_top + below_top)

    def footer(self, x, y):
        """Footer actions right of 680 keep their distance from the right edge."""
        return self._at(x + self.span - 1080 if x >= 680 else x, y)

    def hand(self, x, y):
        """A point on the three-by-two hand grid, or on an inspected face beside the park."""
        return self._at(self.cards_x + (x - 355) * self.face, 109 + (y - 109) * self.face)

    def readings(self, x, y):
        """A point in the club readings panel and its four inspection buttons."""
        left, top, width = self.readings_at
        button = (width - 34) / 2
        column, offset = (1, x - 167) if x >= 163 else (0, x - 29)
        return self._at(left + 11 + column * (button + 8) + offset * button / 130, top + y - 464)

    def buy_row(self, x, y):
        """The read-only Buy Row keeps its approved offers centred on the 1080 canvas."""
        return round(self.left + x * self.scale), round(self.top + y * self.scale)

    def buy_rail(self, x, y):
        """The Buy Row's deck, readings and help rail ends with Back to hand once wider than 1080."""
        extra = self.span - 1080
        return self._at(x + extra + min(extra, 1), y)

    def buy_help_rail(self):
        """The window box of the Buy Row rail between the deck panel and the readings."""
        return (*self.buy_rail(818, BUY_HELP_SPAN[0]), *self.buy_rail(1062, BUY_HELP_SPAN[1]))

    def pinch_rail(self, x, y):
        """A point on the pinch-hit rail beside the park.

        Approved columns are 232 units wide, 242 apart, with a 174-unit face 29 units in.
        Points keep their offset from the face's left edge; points on the face scale with it.
        Symbol help from y 510 starts two units in from the rail.
        """
        f = self.face
        if y >= 510:
            return self._at(self.rail_left + (x - 339), y)
        column = min(2, max(0, int((x - 339) // 242)))
        offset = x - (339 + 242 * column + 29)
        if 0 <= offset:
            offset *= f
        face_left = self.rail_left + column * (self.rail_column + 10) + (self.rail_column - 174 * f) / 2
        if y > 394:
            y -= 242 * (1 - f)
        elif y > 152:
            y = 152 + (y - 152) * f
        return self._at(face_left + offset, y)

    def runs_row(self):
        """The header's runs row box: 340 units from x 288, spread with the client (#97)."""
        left = 288 * self.span / 1080
        return (round(left * self.scale), round(self.top + 19 * self.scale),
                round((left + 340) * self.scale), round(self.top + 47 * self.scale))


def check_home_marker(image, home, name):
    """The opening header's Home marker follows its club's runs, clear of both scores (#97).

    The runs row reads as ink runs: two per score ("SF", "0"), then the pennant and
    **Home** label. Bright score ink is pale (blue 160 or more); bright marker ink is
    gold. A run holding both means a score and the marker overlap.
    """
    desk = OpeningDesk(image.size)
    left, top, right, bottom = desk.runs_row()
    unit = desk.scale

    def column(x):
        pale = gold = 0
        ink = False
        for y in range(top, bottom):
            pixel = image.getpixel((x, y))
            ink = ink or sum(abs(a - b) for a, b in zip(pixel, HEADER)) > 60
            if max(pixel) > 200:
                pale, gold = (pale + 1, gold) if pixel[2] >= 160 else (pale, gold + 1)
        return ink, pale, gold

    runs = []
    for x in range(left, right):
        ink, pale, gold = column(x)
        if not ink:
            continue
        if runs and x - runs[-1]["right"] < 5 * unit:
            run = runs[-1]
            run["right"], run["pale"], run["gold"] = x, run["pale"] + pale, run["gold"] + gold
        else:
            runs.append({"left": x, "right": x, "pale": pale, "gold": gold})
    shown = [(round((r["left"] - left) / unit), round((r["right"] - left) / unit),
              "gold" if r["gold"] else "pale") for r in runs]
    where = f"{name}: runs row ink {shown} (units from the row's left edge)"
    require(all(not (r["pale"] and r["gold"]) for r in runs), f"A score overlaps the Home marker. {where}")
    marker = [i for i, r in enumerate(runs) if r["gold"]]
    require(len(marker) == 2 and marker[1] == marker[0] + 1 and len(runs) == 6,
            f"Expected both scores and one pennant and Home label. {where}")
    pennant, label = marker
    require(pennant == (2 if home == "sf" else 4), f"The Home marker must follow {home.upper()}'s runs. {where}")
    require(runs[pennant]["left"] - runs[pennant - 1]["right"] >= 6 * unit,
            f"The pennant must clear its club's runs. {where}")
    if label + 1 < len(runs):
        require(runs[label + 1]["left"] - runs[label]["right"] >= 12 * unit,
                f"A visible gap must separate Home from the next score. {where}")


# The alternating paper of the symbol-help rows in src/tabletop/card_help.rs.
HELP_ROW_PAPERS = ((248, 238, 217), (237, 220, 186))
# The Buy Row rail between the Free Agent Deck panel and the club readings.
BUY_HELP_SPAN = (132, 477)


def buy_help_rows(image, desk):
    """The paper rows of the Buy Row symbol help as (paper, top, bottom) window rows.

    The probe column lies in the frame's left padding, where only the frame's
    border and the rule between rows interrupt the paper.
    """
    x, start = desk.buy_rail(823, BUY_HELP_SPAN[0])
    _, end = desk.buy_rail(823, BUY_HELP_SPAN[1])
    rows = []
    for y in range(start, end):
        paper = image.getpixel((x, y))
        if paper not in HELP_ROW_PAPERS:
            continue
        if rows and rows[-1][0] == paper and rows[-1][2] == y:
            rows[-1][2] = y + 1
        else:
            rows.append([paper, y, y + 1])
    return [tuple(row) for row in rows]


def settled_buy_help(bounds, path, desk, shown):
    """Capture the Buy Row once its help rail is settled and `shown(rows)` holds."""
    return capture_when(bounds, path, lambda image: shown(buy_help_rows(image, desk)),
                        settled=desk.buy_help_rail())


def check_buy_help_fits(image, desk, slot, player):
    """Each symbol row keeps its text, descenders included, clear of the row's edges.

    Upper-row offers open help from y 151 and lower-row offers from y 333, with
    68 units per symbol (#44). Help for the lower row may grow upward to fit,
    so its bottom edge stays put above the readings.
    """
    name = player["name"]
    rows = buy_help_rows(image, desk)
    count = 2 if player["pinch_hitter"] else 1
    require([paper for paper, _, _ in rows] == list(HELP_ROW_PAPERS[:count]),
            f"{name}'s help needs {count} alternating symbol rows, found {rows}")
    _, start = desk.buy_rail(0, BUY_HELP_SPAN[0])
    _, end = desk.buy_rail(0, BUY_HELP_SPAN[1])
    require(start < rows[0][1] and rows[-1][2] < end,
            f"{name}'s help must stay between the Free Agent Deck and the readings")
    tolerance = 3 * desk.scale + 1
    if slot <= 3:
        _, edge = desk.buy_rail(0, 151)
        require(abs(rows[0][1] - edge) <= tolerance, f"{name}'s help must open at the upper offer row")
    else:
        _, edge = desk.buy_rail(0, 333 + 68 * count)
        require(abs(rows[-1][2] - edge) <= tolerance, f"{name}'s help must end above the readings")
    left, _ = desk.buy_rail(870, 0)
    right, _ = desk.buy_rail(1059, 0)
    band = max(1, round(desk.scale))
    for paper, top, bottom in rows:
        for y in (*range(top, top + band), *range(bottom - band, bottom)):
            ink = [x for x in range(left, right) if image.getpixel((x, y)) != paper]
            require(not ink, f"{name}'s symbol text must clear its row edges; window row {y} "
                    f"of rows {top}..{bottom} has ink at x {ink[:1]}..{ink[-1:]}")


def check_fresh_desktop(executable, assets, root):
    save = root / "fresh-desktop.json"
    log = root / "fresh-desktop.log"
    with launch(executable, save, assets, log, "sf", title=TITLE,
                args=("--seed", "0"), origin=(0, 0), game_one=True,
                startup_timeout=STARTUP_TIMEOUT) as (game, window, bounds):
        def opening_rendered(image):
            if (status := game.poll()) is not None:
                raise RuntimeError(f"Game exited with status {status}. See {log}")
            desk = OpeningDesk(image.size)
            return (image.getpixel(desk.readings(42, 537)) == PANEL
                    and image.getpixel(desk.footer(713, 669)) == DISABLED)

        fresh = capture_when(bounds, root / "fresh-desktop.png", opening_rendered)
        check_home_marker(fresh, "ny", "Seed-0 fresh desktop")
        close(game, window)
    return position(save)


def replay_desktop(executable, assets, root, size, visitor_index, reserve_index, expected, home):
    from PIL import ImageChops

    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(expected.initial)
    width, height = size
    seats = ("sf", "ny")
    scale = min(width / 1080, height / 720)
    desk = OpeningDesk(size)

    def open_seat(index, label):
        return launch(executable, save, assets, root / f"{label}.log", seats[index],
                      title=TITLE, origin=(0, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT)

    def resize(window):
        xdotool("windowsize", "--sync", window, *size)
        bounds = (0, 0, width, height)
        wait_for(lambda: client_bounds(window) == bounds, f"{size} opening client")
        return bounds

    def capture(bounds, name, target, color):
        return capture_when(bounds, root / f"{name}.png",
                            lambda image: image.getpixel(target) == color)

    def move(window, target):
        xdotool("mousemove", "--window", window, *target, "sleep", "0.14")

    set_on_deck = desk.footer(713, 669)
    # Hand help and the chosen face's outline, read on the hand grid.
    help_paper = desk.symbol_help(305, 10)
    chosen_outline = desk.hand(815, 230)

    with open_seat(reserve_index, "reserve") as (game, window, _):
        bounds = resize(window)
        require(save.read_bytes() == expected.initial, "Opening must preserve the exact starting record")
        opening = capture(bounds, "opening-disabled", set_on_deck, DISABLED)
        check_home_marker(opening, home, f"{width} × {height} opening")
        before = file_digest(save)
        move(window, desk.hand(441, 222))
        read = capture(bounds, "hover-without-selection", help_paper, PAPER)
        require(read.getpixel(set_on_deck) == DISABLED,
                "Hover must leave Set On Deck disabled")
        if size == SIZES[0]:
            # The first three Tab stops are the top three faces. Enter selects
            # the focused face, with the same pending revision as a click.
            for _ in range(3):
                xdotool("key", "--clearmodifiers", "Tab", "sleep", "0.14")
            xdotool("key", "--clearmodifiers", "Return")
        else:
            click(window, desk.hand(908, 228))
        selected = capture(bounds, "opening-selected", set_on_deck, GOLD)
        require(selected.getpixel(chosen_outline) == GOLD, "The chosen face needs a visible outline")
        move(window, desk.hand(441, 222))
        read = capture(bounds, "selection-with-other-hover", help_paper, PAPER)
        require(read.getpixel(chosen_outline) == GOLD and read.getpixel(set_on_deck) == GOLD,
                "Reading another card must leave the selection and footer action visible")
        move(window, desk.footer(440, 659))
        capture(bounds, "selection-without-hover", help_paper, BACKGROUND)

        click(window, desk.readings(94, 543))
        point = desk.buy_row
        capture(bounds, "buy-row", desk.buy_rail(829, 95), PANEL)
        move(window, point(672, 501))
        outline_start, outline_y = point(767, 386)
        price_left, _ = point(774, 386)

        def outline_pixels(image):
            return [x for x in range(outline_start, price_left)
                    if image.getpixel((x, outline_y)) == POINTED]

        market = capture_when(bounds, root / "lower-row-buy-help.png",
                              lambda image: image.getpixel(desk.buy_rail(1052, 342)) == PAPER and outline_pixels(image))
        for badge_y in (111, 386):
            start, row = point(774, badge_y)
            end, _ = desk.buy_rail(818, badge_y)
            pixels = [x for x in range(start, end) if market.getpixel((x, row)) == PRICE]
            require(pixels and end - max(pixels) - 1 >= round(12 * scale) - 1,
                    "The price badge must clear the deck panel and the lower-row tooltip")
        require(price_left - max(outline_pixels(market)) - 1 >= round(2 * scale) - 1,
                "The price badge must also clear the hovered face's outline")
        # Every offer's symbol help fits its rows (#98). The pointer first leaves
        # the faces so a capture cannot read the previous offer's help.
        away = point(795, 240)
        rail = desk.buy_help_rail()

        def clear_buy_help():
            move(window, away)
            settled_buy_help(bounds, root / "buy-help-cleared.png", desk, lambda rows: not rows)

        helps = {}
        for offer in expected.offers:
            slot, player = offer["slot"], offer["player"]
            clear_buy_help()
            move(window, point(155 + 258 * ((slot - 1) % 3), 230 if slot <= 3 else 501))
            count = 2 if player["pinch_hitter"] else 1
            shown = settled_buy_help(bounds, root / f"buy-help-slot-{slot}.png", desk,
                                     lambda rows, count=count: len(rows) == count)
            check_buy_help_fits(shown, desk, slot, player)
            helps[slot] = shown.crop(rail)
        # Keyboard focus reaches the same help. With nothing focused, the Buy
        # Row's first Tab stops are its offers in slot order.
        clear_buy_help()
        last = expected.offers[-1]
        for _ in range(last["slot"]):
            xdotool("key", "--clearmodifiers", "Tab", "sleep", "0.14")
        focused = settled_buy_help(bounds, root / "buy-help-keyboard.png", desk, bool)
        check_buy_help_fits(focused, desk, last["slot"], last["player"])
        require(ImageChops.difference(focused.crop(rail), helps[last["slot"]]).getbbox() is None,
                f"Keyboard focus must show the same help as hovering {last['player']['name']}")
        back = desk.footer(967, 681)
        click(window, back)
        capture(bounds, "after-market-selection", set_on_deck, GOLD)
        for x, name in ((94, "sf-dugout"), (233, "ny-dugout")):
            click(window, desk.readings(x, 580))
            capture(bounds, name, desk.footer(888, 669), PANEL)
            click(window, back)
        require(file_digest(save) == before, "Selection and public inspections must keep the same save")
        click(window, desk.footer(779, 681))
        wait_for(lambda: file_digest(save) == expected.pending_digest, "the exact reserved card and replacement")
        close(game, window)

    with open_seat(reserve_index, "reserved-reopened") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "reserved-hand-reopened", desk.readings(42, 537), PANEL)
        click(window, desk.readings(232, 543))
        capture(bounds, "my-on-deck", desk.footer(888, 669), PANEL)
        require(file_digest(save) == expected.pending_digest, "My On Deck inspection changed the pending save")
        close(game, window)

    with open_seat(1 - reserve_index, "keep-reopened") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "other-manager-reopened", set_on_deck, DISABLED)
        click(window, desk.readings(232, 543))
        observer = capture(bounds, "other-on-deck-empty", desk.footer(888, 669), PANEL)
        require(observer.getpixel(desk.hand(470, 260)) == BACKGROUND, "An opponent's On Deck face must stay private")
        click(window, desk.footer(967, 681))
        click(window, desk.footer(967, 681))
        wait_for(lambda: file_digest(save) == expected.opener_digest, "the exact Visitor opener")
        close(game, window)

    with open_seat(visitor_index, "visitor") as (game, window, _):
        bounds = resize(window)
        capture(bounds, "visitor-opener", desk.readings(42, 537), PANEL)
        capture(bounds, "play-awaits-selection", set_on_deck, DISABLED)
        close(game, window)


def regulation_managers(executable, assets, root, initial, *, reserve=False):
    save = root / "managers.json"
    if initial is not None:
        save.write_bytes(initial)
    trace = []
    with ExitStack() as exits:
        transcript = exits.enter_context((root / "regulation.jsonl").open("w"))
        seats = ("sf", "ny")
        sessions = {seat: exits.enter_context(ExitStack()) for seat in seats}

        def open_seat(seat, evidence, *, seed=False):
            return sessions[seat].enter_context(
                manager(executable, save, assets, evidence, transcript, seat,
                        args=("--seed", "0") if seed else (), game_one=True)
            )

        def choose(seat, kind, name):
            return trace_click(requests[seat], seat, trace, save, kind, name)

        requests = {seat: open_seat(seat, root, seed=initial is None and seat == "sf") for seat in seats}
        reserved = {}
        for seat, serial in zip(seats, (13, 60)):
            request = requests[seat]
            if reserve:
                identity = f"ST-{serial:03d}"
                activate(request, "component", f"inspect-{identity}")
                view = activate(request, "choice", f"set-on-deck-{identity}")["observation"]
                reserved[seat] = view["rosters"][seats.index(seat)]["on_deck"]
            else:
                activate(request, "choice", "keep-six")
        opener = save.read_bytes()
        visitor = observe(requests["sf"])
        identity = "ST-002"
        activate(requests["sf"], "component", f"inspect-{identity}")
        read_piles(requests["sf"], save, visitor["observation"], reserved.get("sf"))
        require(f"play-{identity}" in names(observe(requests["sf"]), "choice"),
                "Returning from the opening desk must retain the Visitor's selected player")

        # See tests/game_one.rs for the printed-rule expectations on both seed-0 routes.
        sf = (2, 9, 15, 3, 14, 1 if reserve else 13)
        ny = (58, 46, 51, 52, 53, 54 if reserve else 60)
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

        for seat, request in requests.items():
            final = observe(request)
            view = final["observation"]
            choices = SAVE_CHOICES if reserve else SAVE_CHOICES - {"visitor-save-on-deck"}
            require(view["acting_manager"] == "san_francisco"
                    and names(final, "choice") == (choices if seat == "sf" else set())
                    and all(r["hand_count"] == 0 and len(r["in_play"]) == 6 for r in view["rosters"])
                    and [diamond["score"] for diamond in view["field"]["diamonds"]] == [5, 2]
                    and [hit["hit"] for hit in view["field"]["threatened"]] == (["single"] * 2 if reserve else ["triple"])
                    and view["game_one_end"]["status"] == "visitor_save",
                    "Regulation must end with only the Visitor eligible to answer Home's hits")

    (root / "regulation-controls.json").write_text(json.dumps([vars(item) for item in trace], indent=2) + "\n")
    return opener, trace, save.read_bytes()


def regulation_desktop(executable, assets, root, size, replay):
    root.mkdir()
    opener, trace, expected = replay
    save = root / "desktop.json"
    save.write_bytes(opener)
    width, height = size
    scale, park, faces = geometry(size)
    desk = OpeningDesk(size)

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
                    picture("visitor-opener", lambda image: image.getpixel(desk.readings(42, 537)) == PANEL)
                    point = desk.hand(442 + 233 * (index % 3), 230 if index < 3 else 498)
                else:
                    face = faces[index]
                    rendered = picture("hand", lambda image: faces_visible(image, faces[:len(hand)], scale)
                                       and harbor_rendered(image, park)
                                       and image.getpixel(((park[0] + park[2]) // 2, park[3] + 2)) == BOARD)
                    check_park(rendered, park)
                    point = ((face[0] + face[2]) // 2, (face[1] + face[3]) // 2)
            elif entry.name.startswith("play-ST-"):
                if step == 2:
                    picture("visitor-play", lambda image: image.getpixel(desk.footer(713, 669)) == GOLD)
                    point = desk.footer(780, 682)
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


def tied_regulation(executable, assets, root, *, home_reserves=False):
    root.mkdir()
    save = root / "managers.json"
    with ExitStack() as exits:
        transcript = exits.enter_context((root / "seats.jsonl").open("w"))
        sf = exits.enter_context(manager(executable, save, assets, root, transcript, "sf",
                                         args=("--seed", "61"), game_one=True))
        ny = exits.enter_context(manager(executable, save, assets, root, transcript, "ny", game_one=True))
        activate(sf, "component", "inspect-ST-011")
        activate(sf, "choice", "set-on-deck-ST-011")
        if home_reserves:
            activate(ny, "component", "inspect-ST-050")
            activate(ny, "choice", "set-on-deck-ST-050")
        else:
            activate(ny, "choice", "keep-six")
        closer = 51 if home_reserves else 50
        for pair in ((5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, closer)):
            for request, serial in zip((sf, ny), pair):
                play(lambda kind, name: activate(request, kind, name), f"ST-{serial:03d}")
                decision = observe(request)["observation"]["decision"]
                if not decision:
                    continue
                if decision["decision"] == "glove":
                    activate(request, "component", "glove-hit-box-1")
                    activate(request, "choice", "commit-glove-target")
                elif decision["decision"] == "remove_runners":
                    activate(request, "choice", "commit-runner-targets")
    return save.read_bytes()


def visitor_save_managers(executable, assets, root, pending, case):
    root.mkdir()
    save = root / "managers.json"
    save.write_bytes(pending)
    with ExitStack() as exits:
        transcript = exits.enter_context((root / "seats.jsonl").open("w"))
        sf, ny = (exits.enter_context(manager(executable, save, assets, root, transcript, seat,
                                              game_one=True)) for seat in ("sf", "ny"))
        visitor, home = (observe(request)["observation"] for request in (sf, ny))
        reserved = visitor["rosters"][0].get("on_deck")
        require("on_deck" not in home["rosters"][0] and home["decision"] is None,
                "Home may not see Visitor's reserved face or choose a Save")
        blind = position(save)["clubs"][0]["lineup"][-1]["identity"]
        require(all(f'"identity": "{blind}"' not in json.dumps(observe(request)) for request in (sf, ny)),
                "The top Lineup identity leaked before the Save")
        read_piles(sf, save, visitor, reserved)
        read_piles(ny, save, home, home["rosters"][1].get("on_deck"))
        if reserved:
            reading = activate(sf, "component", "inspect-save-on-deck")
            require(reading["table"]["visitor_save_inspection"]["card"] == reserved
                    and save.read_bytes() == pending, "Inspect the exact On Deck player without committing")
        current = activate(sf, "choice", case.source)
        glove = None
        if current["observation"]["field"]["glove_pending"]:
            glove = save.read_bytes()
            activate(sf, "component", "glove-hit-box-2")
            read_piles(sf, save, current["observation"])
            require("commit-glove-target" in names(observe(sf), "choice") and save.read_bytes() == glove,
                    "The Glove selection and pending Save must survive inspections")
            require(not names(observe(ny), "choice"), "Home cannot choose the Save's target")
            current = activate(sf, "choice", "commit-glove-target")
        require((glove is not None) == case.glove, "The Save must leave a Glove target exactly when expected")
        final = current["observation"]
        extra = case.extra_inning
        home_reply = observe(ny)
        require([diamond["score"] for diamond in final["field"]["diamonds"]] == list(case.runs)
                and final["standing"]["wins"] == ([0, 0] if extra else [1, 0])
                and not final["field"]["threatened"]
                and all(reply["table"]["stadium"]["prompt"] == case.outcome for reply in (current, home_reply))
                and home_reply["observation"]["field"] == final["field"],
                "Both seats must see the expected runs, wins and outcome")
        if extra:
            field = visitor["field"]
            require(not field["threatened"] and all(any(diamond["bases"]) for diamond in field["diamonds"])
                    and final["field"]["diamonds"] == field["diamonds"]
                    and final["rosters"][0]["dugout"][-1]["card"] == reserved,
                    "The cycle-only Save must move the card and preserve both tied diamonds")
            for index, (seat, reply) in enumerate((("sf", current), ("ny", home_reply))):
                view = reply["observation"]
                hand = {entry["card"]["identity"]: entry["pinch_hitter"] for entry in view["decision"]["hand"]}
                require(hand == TIE_HANDS[seat] and view["rosters"][index]["lineup"],
                        f"{seat.upper()} must hold its expected extra-inning hand and keep a Lineup")
        committed = save.read_bytes()
        with manager(executable, save, assets, root, transcript, "sf", game_one=True) as reopened:
            require(observe(reopened)["observation"] == final and save.read_bytes() == committed,
                    "Reopening must keep the final result and save bytes")
    return glove, committed


def visitor_save_desktop(executable, assets, root, size, pending, case, expected):
    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(pending)
    at = partial(design_point, size)
    bounds = (0, 0, *size)

    def open_seat(seat, label):
        return launch(executable, save, assets, root / f"{label}.log", seat, title=TITLE,
                      origin=(0, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT)

    def resize(window):
        xdotool("windowsize", "--sync", window, *size)
        wait_for(lambda: client_bounds(window) == bounds, f"actual {size} Save client")

    def capture(label, ready):
        return capture_review(bounds, root / f"{label}.png", ready)

    def capture_result(label, seat, window):
        if not case.extra_inning:
            capture(f"{label}-final", lambda image: image.getpixel(at(1142, 363)) == SCOREBOOK_PAPER)
            return
        # The extra-inning desk lacks the regulation features capture_review waits for.
        capture_when(bounds, root / f"{label}-extra-commitment.png", EXTRA_COMMITMENT_OPENED)
        for identity, pinch in TIE_HANDS[seat].items():
            serial = int(identity.removeprefix("ST-"))
            image = select_extra(save, seat, serial, window, size,
                                 lambda name, ready, **options: capture_when(
                                     bounds, root / f"{label}-{identity}-{name}.png", ready, **options))
            require(extra_pinch_color(image) == (PANEL if pinch else DISABLED),
                    f"Pinch hit must be {'available' if pinch else 'disabled'} with {identity} selected")
        require(save.read_bytes() == final, f"{label} selections changed the extra-inning save")

    glove, final = expected
    source = case.source
    with open_seat("sf", "visitor") as (_, window, _):
        resize(window)
        back_sample = (*at(1452, 427), *at(1552, 597))
        capture("sources", lambda image: image.crop(back_sample).getcolors(50) is None)
        if source == "visitor-save-on-deck":
            move(window, at(1250, 525))
            capture("on-deck-help", lambda image: image.getpixel(at(1700, 843)) == PAPER)
        source_x = {"visitor-save-on-deck": 1251, "visitor-save-lineup": 1502, "decline-visitor-save": 1753}[source]
        click(window, at(source_x, 743))
        next_save = glove if glove is not None else final
        wait_for(lambda: save.read_bytes() == next_save, source)
        if glove is not None:
            image = capture("glove-pending", lambda image: selection_is(image, None, action_y=736))
            check_save_projections(image)
            click(window, choice_point(size, 2))
            capture("glove-selected", lambda image: selection_is(image, 2, action_y=736))
            require(save.read_bytes() == glove, "Selecting a Save target changed the save")
            click(window, at(1702, 720))
            wait_for(lambda: save.read_bytes() == final, "Use Glove")
        capture_result("visitor", "sf", window)
    with open_seat("ny", "home-reopened") as (_, window, _):
        resize(window)
        capture_result("home", "ny", window)
        require(save.read_bytes() == final, "Reopening the result changed the save")


def write_save_checkpoint(root, pending, glove):
    if glove is not None:
        (root / "glove.json").write_bytes(glove)
    # Publish the pending position last so a restart can identify a complete manager run.
    checkpoint = root / "pending.json.tmp"
    checkpoint.write_bytes(pending)
    checkpoint.replace(root / "pending.json")


def run_save_case(executable, assets, root, case, pending, sizes):
    expected = visitor_save_managers(executable, assets, root, pending, SAVE_CASES[case])
    write_save_checkpoint(root, pending, expected[0])
    for width, height in sizes:
        visitor_save_desktop(executable, assets, root / f"{width}x{height}",
                             (width, height), pending, SAVE_CASES[case], expected)


def read_save_checkpoint(root, *, needs_glove=False):
    pending_path = root / "pending.json"
    committed_path = root / "managers.json"
    glove_path = root / "glove.json"
    require(pending_path.is_file() and committed_path.is_file()
            and (not needs_glove or glove_path.is_file()),
            f"Missing completed manager evidence in {root}")
    pending = pending_path.read_bytes()
    committed = committed_path.read_bytes()
    glove = glove_path.read_bytes() if needs_glove else None
    require(pending and committed and pending != committed
            and (glove is None or (glove and glove != pending and glove != committed)),
            f"Incomplete manager checkpoint in {root}")
    return pending, glove, committed


def restore_save_checkpoint(source, root, *, needs_glove=False, with_choices=False):
    pending, glove, committed = read_save_checkpoint(source, needs_glove=needs_glove)
    root.mkdir()
    (root / "managers.json").write_bytes(committed)
    if with_choices:
        (root / "choices.json").write_bytes((source / "choices.json").read_bytes())
    write_save_checkpoint(root, pending, glove)
    print(f"Replaying manager evidence from {source}", flush=True)
    return pending, glove, committed


def replay_save_case(executable, assets, root, evidence, case, size):
    pending, glove, committed = restore_save_checkpoint(
        evidence / case, root, needs_glove=SAVE_CASES[case].glove,
    )
    width, height = size
    visitor_save_desktop(executable, assets, root / f"{width}x{height}",
                         size, pending, SAVE_CASES[case], (glove, committed))


def extra_inning_managers(executable, assets, root):
    # Keep NY's known Glove for the pair. ST-051 closes regulation in its place.
    regulation = tied_regulation(executable, assets, root / "regulation", home_reserves=True)
    root_save = root / "tied.json"
    root_save.write_bytes(regulation)
    with (root / "visitor-save.jsonl").open("w") as transcript:
        with manager(executable, root_save, assets, root, transcript, "sf", game_one=True) as sf:
            view = activate(sf, "choice", "decline-visitor-save")["observation"]
            require([diamond["score"] for diamond in view["field"]["diamonds"]] == [2, 2],
                    "Seed 61 must reach extra innings at 2–2")

    expected = None
    position_before_commit = root_save.read_bytes()
    for source in ("hand", "on-deck", "lineup"):
        case = root / source
        case.mkdir()
        save = case / "managers.json"
        save.write_bytes(position_before_commit)
        with (case / "seats.jsonl").open("w") as transcript:
            def open_manager(seat):
                return manager(executable, save, assets, case, transcript, seat, game_one=True)

            with open_manager("sf") as sf, open_manager("ny") as ny:
                before = observe(sf)
                activate(ny, "component", "inspect-ST-059")
                if source != "hand":
                    activate(ny, "component", "pinch-hit-options")
                require(observe(sf) == before and save.read_bytes() == position_before_commit,
                        "Inspecting a private choice changed the other seat or save")
                choice = "commit-extra-ST-059" if source == "hand" else f"pinch-hit-{source}"
                waiting = activate(ny, "choice", choice)
                require(waiting["observation"]["decision"] is None and not names(waiting, "choice"),
                        "NY must wait after sealing its commitment")
                outstanding = observe(sf)
                require(outstanding["observation"]["extra_commitments"] == [False, True]
                        and "extra_pair" not in outstanding["observation"]["field"],
                        "SF saw a card before sealing its own choice")
                if expected is None:
                    expected = outstanding
                require(outstanding == expected, f"{source} changed the complete SF observation")
                sealed = save.read_bytes()

            with open_manager("sf") as sf:
                require(observe(sf) == outstanding and save.read_bytes() == sealed,
                        f"Reopening after {source} changed the outstanding seat or save")
                if source != "on-deck":
                    continue
                activate(sf, "component", "inspect-ST-009")
                revealed = activate(sf, "choice", "commit-extra-ST-009")
                require(revealed["observation"]["decision"] is None and not names(revealed, "choice"),
                        "SF cannot select NY's Glove target")
                pending = save.read_bytes()

            with open_manager("ny") as ny:
                view = observe(ny)["observation"]
                decision = view["decision"]
                batter, defender = view["field"]["extra_pair"]
                require(batter["identity"] == "ST-009" and defender["identity"] == "ST-050"
                        and decision["decision"] == "glove" and len(decision["targets"]) == 2
                        and all(target["target"]["card"] == batter for target in decision["targets"]),
                        "NY must choose between SF's two revealed singles")
                for role, card in (("defender", defender), ("batter", batter)):
                    inspected = activate(ny, "component", f"inspect-glove-{role}")
                    reading = inspected["table"]["glove_inspection"]
                    require(reading and reading["card"] == card and save.read_bytes() == pending,
                            f"Wrong card or changed save for {role} inspection")
                activate(ny, "component", "glove-hit-box-1")
                result = activate(ny, "choice", "commit-glove-target")["observation"]
                require([diamond["score"] for diamond in result["field"]["diamonds"]] == [3, 2],
                        "SF must win 3–2 after NY cancels the first single")
            final = save.read_bytes()
    # The checkpoint is complete after the three privacy comparisons and the Glove route.
    (root / "managers.json").write_bytes(final)
    write_save_checkpoint(root, pending, None)


def extra_inning_desktop(executable, assets, root, size, checkpoint):
    pending, _, final = read_save_checkpoint(checkpoint)
    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(pending)
    at = partial(design_point, size)
    bounds = (0, 0, *size)

    def open_seat(seat):
        return launch(executable, save, assets, root / f"{seat}.log", seat, title=TITLE,
                      origin=(0, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT)

    def resize(window):
        xdotool("windowsize", "--sync", window, *size)
        wait_for(lambda: client_bounds(window) == bounds, f"actual extra-inning client {size}")

    def take(label, ready):
        return capture_review(bounds, root / f"{label}.png",
                              lambda image: border_at(image, 300, 786, (SCOREBOOK_GOLD,))
                              and ready(image))

    with open_seat("sf") as (_, window, _):
        resize(window)
        take("visitor-observes-joint-reveal", no_choices)
        require(save.read_bytes() == pending, "Visitor observation changed the pending reveal")
    with open_seat("ny") as (_, window, _):
        resize(window)
        frame = take("home-glove", lambda image: selection_is(image, None, action_y=803))
        check_save_projections(frame, action_top=779)
        click(window, choice_point(size, 1))
        take("home-glove-selected", lambda image: selection_is(image, 1, action_y=803))
        require(save.read_bytes() == pending, "Glove selection changed the save before confirmation")
        click(window, at(1310, 803))
        wait_for(lambda: save.read_bytes() == final, "the manager's settled extra-inning save")
        take("settled-scorebook", lambda image: image.getpixel(at(1142, 363)) == SCOREBOOK_PAPER)


# The two seed-61 routes start from the same legal regulation tie. The long route
# supplies the earned final position. The other route exercises a blind PH
# against an empty Lineup after one manager has already sealed their choice.
def extra_play(request, serial, source=None):
    card = f"ST-{serial:03d}"
    activate(request, "component", f"inspect-{card}")
    if source is None:
        return activate(request, "choice", f"commit-extra-{card}")
    activate(request, "component", "pinch-hit-options")
    return activate(request, "choice", f"pinch-hit-{source}")


def late_extra_managers(executable, assets, root, case):
    save = root / "managers.json"
    save.write_bytes(tied_regulation(executable, assets, root / "regulation"))
    with (root / "seats.jsonl").open("w") as transcript, ExitStack() as exits:
        sf, ny = (exits.enter_context(manager(executable, save, assets, root, transcript, seat,
                                              game_one=True)) for seat in ("sf", "ny"))
        activate(sf, "choice", "decline-visitor-save")
        if case == "pinch-hit":
            extra_play(sf, 13)
            extra_play(ny, 51)
        extra_play(sf, 15)
        extra_play(ny, 59, "lineup")
        for base in ((1, 2) if case == "pinch-hit" else (2,)):
            activate(ny, "component", f"runner-base-{base}")
        activate(ny, "choice", "commit-runner-targets")

        if case == "pinch-hit":
            for sf_card, ny_card, source in (
                (9, 57, None), (1, 58, None), (8, 55, None), (14, 49, "lineup"),
                (8, 60, None), (6, 46, "lineup"), (14, 59, "lineup"),
            ):
                extra_play(sf, sf_card, source)
                extra_play(ny, ny_card)
                if sf_card == 6:
                    activate(ny, "component", "glove-hit-box-1")
                    activate(ny, "choice", "commit-glove-target")
            extra_play(ny, 46)
            before = observe(sf)["observation"]
            club = before["rosters"][0]
            require(club["lineup"] == 0 and len(club["dugout"]) == 2,
                    "SF must start the blind PH with a two-card Dugout and empty Lineup")
            pending = save.read_bytes()
            after = extra_play(sf, 12, "lineup")["observation"]
            events = after["events"][len(before["events"]):]
            require(events[0]["event"] == "pinch_hit" and events[0]["recycled"] == 2
                    and events[1]["event"] == "extra_pair_revealed",
                    "The sealed SF pinch hitter must recycle the Dugout and reveal with NY")
        else:
            for sf_card, ny_card in ((9, 57), (13, 51), (8, 55), (14, 49), (1, 58)):
                extra_play(sf, sf_card, "lineup" if sf_card == 14 else None)
                pending = save.read_bytes()
                after = extra_play(ny, ny_card, "lineup" if ny_card == 58 else None)["observation"]
            require([diamond["score"] for diamond in after["field"]["diamonds"]] == [7, 7],
                    "The first late recycle must follow the 7–7 pair")
            require([event["from"] for event in after["events"][-3:]]
                    == ["dugout", "played_extra_cards", "dugout"],
                    "The 7–7 draw must use both SF recycle pools and the NY Dugout")
            if case == "finish":
                extra_play(sf, 6, "on-deck")
                extra_play(ny, 59)
                pending = save.read_bytes()
                digests = []
                for cards in FINISH_PAIRS:
                    for request, serial in zip((sf, ny), cards):
                        after = extra_play(request, serial)["observation"]
                        digests.append(file_digest(save))
                require([diamond["score"] for diamond in after["field"]["diamonds"]] == [16, 14]
                        and [revenue["total"] for revenue in after["revenue"]] == [18, 19],
                        "The long route must finish SF 16–14 with $18 and $19 in revenue")
                (root / "choices.json").write_text(json.dumps(digests) + "\n")
    write_save_checkpoint(root, pending, None)


def open_extra_window(exits, executable, assets, root, save, size, seat, x=0, *, args=()):
    game, window, _ = exits.enter_context(launch(
        executable, save, assets, root / f"{seat}.log", seat, title=TITLE,
        origin=(x, 0), game_one=True, startup_timeout=STARTUP_TIMEOUT, args=args,
    ))
    width, height = size
    xdotool("windowsize", "--sync", window, width, height)
    bounds = (x, 0, x + width, height)
    wait_for(lambda: client_bounds(window) == bounds, f"actual {width} × {height} {seat} client")
    return game, window, bounds


def check_reading_header(save, window, bounds, size, root):
    """At 10–10, SF's Dugout inspection draws the opening header with two-digit runs (#97)."""
    before = file_digest(save)
    width, field, at = extra_desk(size)
    hand_left = 30 + field + 26
    nav = min((width - hand_left - 46) // 4, 149)
    xdotool("windowraise", window, "windowfocus", "--sync", window)
    capture_when(bounds, root / "sf-10-10.png", extra_ticket_ready)
    click(window, at(hand_left + 2 * (nav + 8) + nav / 2, 166))
    inspection = capture_when(bounds, root / "sf-dugout-10-10.png",
                              lambda image: image.getpixel(OpeningDesk(image.size)._at(10, 30)) == HEADER)
    check_home_marker(inspection, "ny", "SF Dugout at 10–10")
    click(window, OpeningDesk(size).footer(971, 682))
    capture_when(bounds, root / "after-sf-dugout-10-10.png", extra_ticket_ready)
    require(file_digest(save) == before, "Reading SF's Dugout changed the 10–10 save")


def extra_pixel(image, x, y):
    return image.getpixel(design_point(image.size, x, y))


def extra_desk(size):
    width, height = size
    scale = min(width / 1080, height / 720)
    desk_width = min(width / scale, 1280)

    def at(x, y):
        return (round((width - desk_width * scale) / 2 + x * scale),
                round((height - 720 * scale) / 2 + y * scale))

    return desk_width, 328 + round((desk_width - 1080) * 0.53), at


def extra_commit(size):
    width, _, at = extra_desk(size)
    return at(width - 130, 678)


def extra_commit_color(image):
    width, _, at = extra_desk(image.size)
    return image.getpixel(at(width - 225, 666))


def extra_skip_color(image):
    _, field_width, at = extra_desk(image.size)
    return image.getpixel(at(30 + field_width - 91, 77))


def extra_ticket_ready(image):
    return extra_commit_color(image) == DISABLED


def extra_pinch_color(image):
    width, _, at = extra_desk(image.size)
    return image.getpixel(at(width - 410, 666))


def extra_prompt_is(image, prompt):
    """Whether the extra-inning heading starts at its margin and spans the prompt's width.

    Each heading character advances 16 desk units, so a prompt one character longer or
    shorter misses the tolerance at every client size.
    """
    width, field_width, at = extra_desk(image.size)
    scale = min(image.size[0] / 1080, image.size[1] / 720)
    heading = image.crop((*at(field_width + 56, 92), *at(width - 22, 116)))
    ink = heading.convert("L").point(lambda value: 255 if value > 200 else 0).getbbox()
    return (ink is not None and ink[0] / scale < 6
            and abs((ink[2] - ink[0]) / scale - 16 * len(prompt)) < 3)


def extra_hand_painted(image):
    def painted(slot):
        x, y = extra_face_point(image.size, slot)
        return image.crop((x - 20, y - 20, x + 20, y + 20)).getcolors(50) is None

    return all(painted(slot) for slot in range(3))


# The unselected commitment desk, named so a timeout reports the missing part.
EXTRA_COMMITMENT_OPENED = {
    "commitment prompt": lambda image: extra_prompt_is(image, EXTRA_INNING),
    "three painted hand faces": extra_hand_painted,
    "Commit from hand disabled": extra_ticket_ready,
    "Pinch hit disabled": lambda image: extra_pinch_color(image) == DISABLED,
}


def extra_face_span(size, slot):
    """The desk x of a hand face's left edge, its width, and the desk mapping."""
    width, field_width, at = extra_desk(size)
    left = field_width + 56
    span = width - left - 22
    face = (span - 24) // 3
    inset = (span - 3 * face - 24) // 2
    return left + inset + (face + 12) * slot, face, at


def extra_face_point(size, slot):
    left, face, at = extra_face_span(size, slot)
    return at(left + face / 2, 300)


def extra_face_selected(image, slot):
    """Whether the gold selection outline, 3 to 6 desk units outside the face, marks this slot."""
    left, _, at = extra_face_span(image.size, slot)
    return image.getpixel(at(left - 4.5, 300)) == GOLD


def select_extra(save, seat, serial, window, size, capture):
    before = save.read_bytes()
    index = 0 if seat == "sf" else 1
    hand = position(save)["clubs"][index]["hand"]
    slot = next(i for i, card in enumerate(hand) if card["identity"] == f"ST-{serial:03d}")
    unselected = capture("before-select", lambda image: True)
    click(window, extra_face_point(size, slot))
    # Wait for this face's outline: after an earlier selection, Commit from hand is already gold.
    image = capture("selected", {
        f"ST-{serial:03d} outlined": lambda image: [s for s in range(3) if extra_face_selected(image, s)] == [slot],
        "Commit from hand available": lambda image: extra_commit_color(image) == GOLD,
    }, before=unselected)
    require(save.read_bytes() == before, f"Selecting ST-{serial:03d} changed the save")
    return image


def check_previous_pair_help(save, window, bounds, size, root):
    from PIL import ImageChops

    width, field, at = extra_desk(size)
    left = field + 56
    face = (width - left - 46) // 3
    top = 220 + round(face * 1.393)
    first, second = at(left + 4, top + 12), at(left + 4, top + 42)
    thumbnail_top = 143 + round(field * 7 / 12)
    outlines = (at(26, thumbnail_top + 56), at(26, thumbnail_top + 111))
    help_box = (*at(left, top), *at(width - 22, top + 60))
    before = save.read_bytes()
    xdotool("windowraise", window, "windowfocus", "--sync", window)

    def capture(label, ready):
        return capture_when(bounds, root / f"13-13-ny-{label}.png", ready)

    def clear(label):
        move(window, (8, 10))
        capture(label, lambda image: extra_ticket_ready(image) and image.getpixel(first) != PAPER)

    clear("idle")
    move(window, extra_face_point(size, 1))
    private = capture("private-help", lambda image: image.getpixel(first) == PAPER
                      and image.getpixel(second) == (237, 220, 186))
    clear("before-average-help")
    # The third private card ST-056 has the same sole Average symbol as the public pair.
    move(window, extra_face_point(size, 2))
    average = capture("average-help", lambda image: image.getpixel(first) == PAPER
                      and image.getpixel(second) != (237, 220, 186)).crop(help_box)
    for index, seat in enumerate(("sf", "ny")):
        def showing_target(image):
            return (image.getpixel(first) == PAPER
                    and image.getpixel(second) != (237, 220, 186)
                    and image.getpixel(outlines[index]) == SKIP_GOLD
                    and image.getpixel(outlines[1 - index]) != SKIP_GOLD)

        require(not showing_target(private), "Private hand hover must fail the public-thumbnail check")
        clear(f"before-{seat}-thumbnail")
        move(window, at(44, thumbnail_top + 53 + 55 * index))
        public = capture(f"{seat}-thumbnail-help", showing_target)
        require(ImageChops.difference(public.crop(help_box), average).getbbox() is None,
                f"The {seat.upper()} public card must show the same Average runner help as ST-056")
    require(save.read_bytes() == before, "Reading a public thumbnail changed the save")


def late_extra_desktop(executable, assets, root, size, checkpoint, case):
    pending, _, final = read_save_checkpoint(checkpoint)
    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(pending)
    at = partial(design_point, size)
    with ExitStack() as exits:
        if case == "finish":
            digests = json.loads((checkpoint / "choices.json").read_text())
            require(len(digests) == 2 * len(FINISH_PAIRS), "Incomplete final continuation trace")
            windows = {
                seat: open_extra_window(exits, executable, assets, root, save, size, seat,
                                        x=index * (size[0] + 32))
                for index, seat in enumerate(("sf", "ny"))
            }
            check_reading_header(save, *windows["sf"][1:], size, root)
            step = 0
            for cards in FINISH_PAIRS:
                if cards == (1, 60):
                    _, window, bounds = windows["ny"]
                    check_previous_pair_help(save, window, bounds, size, root)
                for seat, serial in zip(("sf", "ny"), cards):
                    _, window, bounds = windows[seat]
                    xdotool("windowraise", window, "windowfocus", "--sync", window)

                    def capture(label, ready, **options):
                        return capture_when(bounds, root / f"{step:02}-{seat}-{label}.png", ready, **options)

                    capture("hand", extra_ticket_ready)
                    select_extra(save, seat, serial, window, size, capture)
                    click(window, extra_commit(size))
                    wait_for(lambda: file_digest(save) == digests[step],
                             f"{seat.upper()} ST-{serial:03d} matches manager choice {step + 1}")
                    step += 1
            for seat, (game, window, bounds) in windows.items():
                capture_when(bounds, root / f"{seat}-final.png",
                             lambda image: extra_pixel(image, 1142, 363) == TICKET_PAPER
                             and extra_pixel(image, 1142, 458) == TICKET_PAPER
                             and extra_pixel(image, 1142, 575) != TICKET_PAPER)
                close(game, window)
        else:
            seat, serial = ("ny", 58) if case == "recycle" else ("sf", 12)
            game, window, bounds = open_extra_window(exits, executable, assets, root, save, size, seat)

            def capture(label, ready, **options):
                return capture_when(bounds, root / f"{label}.png", ready, **options)

            capture("before-recycle", extra_ticket_ready)
            select_extra(save, seat, serial, window, size, capture)
            width, _, desk_point = extra_desk(size)
            click(window, desk_point(width - 338, 678))
            capture("blind-pinch-hit", lambda image: border_at(image, 1142, 345, (SKIP_GOLD,)))
            click(window, at(1753, 741))
            wait_for(lambda: save.read_bytes() == final, "recycle matches manager save")
            capture("in-progress", lambda image: extra_ticket_ready(image)
                    and extra_skip_color(image) == SKIP_GOLD)
            if case == "recycle":
                # The legal ticket works while the face-down packets are moving.
                select_extra(save, seat, 59, window, size, capture)
            else:
                xdotool("key", "--window", window, "space")
            capture("settled", lambda image: extra_skip_color(image) != SKIP_GOLD
                    and extra_commit_color(image) == (GOLD if case == "recycle" else DISABLED))
            close(game, window)
    require(save.read_bytes() == final, "Native final position differs from the manager checkpoint")


def play_game_one(executable, assets, root):
    fresh_position = check_fresh_desktop(executable, assets, root)
    traces = {}
    for seed, reserving in ((0, 1), (2, 0)):
        route = root / f"seed-{seed}"
        route.mkdir()
        traces[seed] = replay_managers(executable, assets, route, seed, reserving)
        if seed == 0:
            require(fresh_position == traces[seed].initial_position,
                    "The fresh desktop deal must match the seed-0 manager position")
    # The opening desk runs before regulation so a later case cannot hide it.
    for size, seed, visitor in zip(SIZES, (0, 2, 2), (0, 1, 1)):
        replay_desktop(executable, assets, root / f"{size[0]}x{size[1]}", size, visitor, 1 - visitor,
                       traces[seed], "ny" if seed == 0 else "sf")
    regulation = root / "regulation"
    regulation.mkdir()
    replay = regulation_managers(executable, assets, regulation, traces[0].initial)
    for size in SIZES:
        regulation_desktop(executable, assets, regulation / f"{size[0]}x{size[1]}", size, replay)
    known = root / "regulation-with-reserves"
    known.mkdir()
    _, _, with_reserve = regulation_managers(executable, assets, known, traces[0].initial, reserve=True)
    tied = tied_regulation(executable, assets, root / "tied-regulation")
    for case, pending in (
        ("decline", replay[2]), ("lineup", replay[2]), ("on-deck", with_reserve), ("tie", tied),
    ):
        run_save_case(executable, assets, root / case, case, pending, SIZES)


def earned_buy_managers(executable, assets, root, *, after_extras=False):
    root.mkdir()
    save = root / "managers.json"
    if after_extras:
        extras = root / "extra-innings"
        extras.mkdir()
        late_extra_managers(executable, assets, extras, "finish")
        save.write_bytes((extras / "managers.json").read_bytes())
    choices = []
    with ExitStack() as exits:
        transcript = exits.enter_context((root / "seats.jsonl").open("w"))
        requests = {
            seat: exits.enter_context(manager(executable, save, assets, root, transcript, seat,
                                             game_one=True, args=("--seed", "53")
                                             if seat == "sf" and not after_extras else ()))
            for seat in ("sf", "ny")
        }

        def choose(seat, kind, name):
            return activate(requests[seat], kind, name)["observation"]

        def commit(seat, name, **evidence):
            view = choose(seat, "choice", name)
            choices.append(dict(seat=seat, name=name, save_digest=file_digest(save), **evidence))
            return view

        if after_extras:
            final = observe(requests["sf"])["observation"]
            runs, revenue, host, first = [16, 14], [18, 19], "san_francisco", "sf"
            purchases = (
                ("sf", (("FA-104", 6, "FA-096", "ST-015", 14),)),
                ("ny", (("FA-096", 4, "FA-115", "ST-058", 11),)),
            )
        else:
            for seat in requests:
                choose(seat, "choice", "keep-six")
            for pair in ((59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)):
                for seat, serial in zip(("ny", "sf"), pair):
                    view = play(partial(choose, seat), f"ST-{serial:03d}")
                    if (view["decision"] or {}).get("decision") == "glove":
                        choose(seat, "component", "glove-hit-box-1")
                        choose(seat, "choice", "commit-glove-target")
            final = choose("ny", "choice", "decline-visitor-save")
            runs, revenue, host, first = [4, 3], [7, 8], "new_york", "ny"
            purchases = (
                ("ny", (("FA-114", 4, "FA-065", "ST-055", 6), ("FA-065", 4, "FA-103", "ST-058", 5))),
                ("sf", ()),
            )
        require(final["final_runs"] == runs and final["standing"]["wins"] == [1, 0],
                f"The genuine game-one result must be SF {runs[0]}–{runs[1]}")
        start = save.read_bytes()
        order = commit("sf", "open-buy-round")
        require(order["balances"] == revenue, f"The earned balances must be {revenue}")
        commit("sf", f"buy-first-{first}")
        for seat, signings in purchases:
            for identity, price, refill, demotion, count in signings:
                offer = choose(seat, "component", "inspect-slot-5")["offers"][4]
                card = offer["player"]["card"]
                require(card["identity"] == identity and offer["cost"] == price,
                        f"Slot five must offer {identity} for ${price}")
                pending = commit(seat, f"sign-5-{card['instance']}")
                require(pending["offers"][4]["player"]["card"]["identity"] == refill,
                        f"The same slot must refill with {refill}")
                eligible = pending["decision"]["eligible"]
                require(len(eligible) == count and eligible[-1]["identity"] == demotion,
                        f"The last of {count} eligible players must be {demotion}")
                choose(seat, "component", f"inspect-{demotion}")
                commit(seat, f"demote-{demotion}-{eligible[-1]['instance']}", eligible=eligible)
            done = commit(seat, "pass")
        require(done["balances"] == [0, 0]
                and [club["active"] for club in done["rosters"]] == [15, 15]
                and done["next_game"]["home"] == host,
                f"Buying must end with {host} hosting, expired balances and two fifteen-player rosters")
    (root / "choices.json").write_text(json.dumps(choices, indent=2) + "\n")
    write_save_checkpoint(root, start, None)


def earned_buy_return_point(source, choices):
    if source is None:
        return 0, None
    checkpoints = [(int(path.stem.removeprefix("after-")), path)
                   for path in source.glob("after-*.json")]
    if not checkpoints:
        return 0, None
    step, checkpoint = max(checkpoints)
    require(1 <= step <= len(choices)
            and file_digest(checkpoint) == choices[step - 1]["save_digest"],
            f"Desktop checkpoint {checkpoint} does not match the manager choice at step {step}")
    return step, checkpoint


def record_earned_step(root, step, save):
    checkpoint = root / f"after-{step:02}.json"
    temporary = checkpoint.with_suffix(".tmp")
    temporary.write_bytes(save.read_bytes())
    temporary.replace(checkpoint)


def earned_demotion(window, capture, scale, count):
    from PIL import ImageChops
    from native_market import GOLD
    from native_signing import center, demotion_action, demotion_faces, secondary_offer_faces

    move(window, (8, 10))
    rest = capture(f"{count}-eligible-and-six-offers",
                   lambda image: demotion_faces(image, count) and secondary_offer_faces(image, wrapped=count > 6))
    faces = demotion_faces(rest, count)
    offers = secondary_offer_faces(rest, wrapped=count > 6)

    def highlight(image, face):
        x = center(face)[0]
        top = face[1]
        return any(image.getpixel((x, y)) == GOLD
                   for y in range(top - round(3 * scale), top + round(5 * scale)))

    def focus(label, face):
        def active(image):
            return highlight(image, face) and demotion_action(image, face, scale)

        require(not active(rest), "An idle frame must fail the demotion hover check")
        move(window, center(face))
        shown = capture(label, active)
        require(all(ImageChops.difference(rest.crop(box), shown.crop(box)).getbbox() is None
                    for box in offers), "Reading the demotion must leave all six market faces visible")
        return shown

    face = faces[-1]
    if count > 8:
        upper = faces[count - 9]
        shown = focus("upper-demotion-highlighted", upper)
        require(ImageChops.difference(rest.crop(face), shown.crop(face)).getbbox() is None,
                "An upper-row action obscures the corresponding lower-row face")
        move(window, (8, 10))
        capture("upper-demotion-dismissed", lambda image: not highlight(image, upper))
    shown = focus("last-eligible-highlighted", face)
    target = demotion_action(shown, face, scale)
    move(window, (target[0], face[3] + round(6 * scale)))
    capture("pointer-path", lambda image: highlight(image, face) and demotion_action(image, face, scale))
    return target


def earned_buy_desktop(executable, assets, root, size, manager_root, previous, *, after_extras=False):
    from PIL import ImageChops
    from native_market import GOLD, PAPER as HELP_PAPER, annotation, card_boxes, row_runs
    from native_purchase_order import order_ready, point
    from native_signing import center, finish_buttons

    choices = json.loads((manager_root / "choices.json").read_text())
    start, _, final = read_save_checkpoint(manager_root)
    require(choices and choices[-1]["save_digest"] == file_digest(manager_root / "managers.json"),
            "The manager trace must reach the completed Buy Round")
    first_demotion = next((step for step, entry in enumerate(choices, 1)
                           if entry["name"].startswith("demote-")), None)
    require(first_demotion is not None, "The manager trace must include a demotion")
    completed, checkpoint = earned_buy_return_point(previous, choices)
    root.mkdir()
    save = root / "desktop.json"
    save.write_bytes(start if checkpoint is None else checkpoint.read_bytes())
    if completed:
        record_earned_step(root, completed, save)
        print(f"Resuming {size[0]}x{size[1]} after verified step {completed}", flush=True)
    scale = min(size[0] / 1080, size[1] / 720)
    at = partial(design_point, size)

    with ExitStack() as exits:
        current = None
        for step, entry in enumerate(choices[completed:], completed + 1):
            seat, name = entry["seat"], entry["name"]
            eligible = entry.get("eligible", [])
            # Reopen at the first pending demotion before making its choice.
            if current != seat or step == first_demotion:
                if current is not None:
                    close(game, window)
                session = root / f"{step:02}-{seat}"
                session.mkdir()
                game, window, bounds = open_extra_window(exits, executable, assets, session, save, size, seat)
                current = seat
            move(window, (8, 10))

            def capture(label, ready):
                return capture_when(bounds, root / f"{step:02}-{label}.png", ready)

            before = file_digest(save)
            if name == "open-buy-round":
                capture("final-scorebook", lambda image: image.getpixel(at(1142, 835)) == SCOREBOOK_PAPER)
                target = at(1550, 925)
            elif name == "buy-first-sf":
                def order_buttons(image):
                    for y in range(round(size[1] * .91), round(size[1] * .985), max(1, round(2 * scale))):
                        spans = row_runs(image, y, SCOREBOOK_GOLD, round(size[0] * .075), size[0] // 2)
                        if len(spans) == 2:
                            return (sum(spans[0]) // 2, y + round(12 * scale))
                    return None

                rest = capture("itemized-revenue", order_buttons)
                left, top = point(size, .68, .73)
                reading_box = (left, top, left + 20, top + 20)
                move(window, point(size, .862, .84))
                capture("last-contributor", lambda image: image.crop(reading_box).getcolors(12) is None
                        and ImageChops.difference(rest.crop(reading_box), image.crop(reading_box)).getbbox())
                xdotool("key", "--window", window, "Escape")
                capture("contributor-dismissed", lambda image: not ImageChops.difference(
                    rest.crop(reading_box), image.crop(reading_box)).getbbox())
                target = order_buttons(rest)
            elif name == "buy-first-ny":
                capture("itemized-revenue", lambda image: order_ready(image, chooser=True))
                target = point(size, 0.92, 0.80)
            elif name.startswith("sign-"):
                market = capture("buy-row", card_boxes)
                offers = card_boxes(market)
                if not after_extras and position(save)["balances"][1] == 4:
                    pricey = offers[2]
                    move(window, center(pricey))
                    capture("unaffordable", lambda image: annotation(image, pricey, scale, HELP_PAPER)
                            and not annotation(image, pricey, scale, GOLD, action=True))
                face = offers[int(name.split("-")[1]) - 1]
                move(window, center(face))
                ready = capture("affordable-signing",
                                lambda image: annotation(image, face, scale, GOLD, action=True))
                target = annotation(ready, face, scale, GOLD, action=True)
            elif name.startswith("demote-"):
                target = earned_demotion(window, capture, scale, len(eligible))
            else:
                require(name == "pass", f"Unexpected earned Buy Round choice {name}")
                ready = capture("finish-buying", lambda image: len(finish_buttons(image, scale)) == 2)
                target = finish_buttons(ready, scale)[0]
            require(file_digest(save) == before, f"Preparing {name} changed the committed save")
            click(window, target)
            wait_for(lambda: file_digest(save) == entry["save_digest"], f"{seat.upper()} commits {name}")
            if after_extras and step == first_demotion:
                close(game, window)
                current = None
                session = root / "recovery"
                session.mkdir()
                recovered = session / "desktop.json"
                with ExitStack() as recovery:
                    game, window, bounds = open_extra_window(
                        recovery, executable, assets, session, recovered, size, seat,
                        args=("--recover-from", str(save)),
                    )
                    require(file_digest(recovered) == before, "Recovery must restore the pending demotion")
                    def recovery_capture(label, ready):
                        return capture_when(bounds, session / f"{label}.png", ready)

                    target = earned_demotion(window, recovery_capture, scale, len(eligible))
                    click(window, target)
                    wait_for(lambda: recovered.read_bytes() == save.read_bytes(), "recovered demotion matches")
                    require(file_digest(save) == entry["save_digest"], "Recovery changed the source save")
                    close(game, window)
            if step < len(choices):
                record_earned_step(root, step, save)
        if current is not None:
            capture("completed-buy-round",
                    lambda image: image.getpixel(point(size, 0.04, 0.26)) == (36, 60, 64))
            close(game, window)
    require(save.read_bytes() == final, "The completed desktop Buy Round must match the manager save")
    if completed < len(choices):
        record_earned_step(root, len(choices), save)
    if after_extras:
        clubs = ("sf", "ny")
        dugout_counts = tuple(len(club["dugout"]) for club in position(save)["clubs"])
        require(dugout_counts == (14, 11), "Both reopened Dugouts must contain the expected In Play survivors")
        for seat in clubs:
            with ExitStack() as reopening:
                session = root / f"reopened-{seat}"
                session.mkdir()
                game, window, bounds = open_extra_window(reopening, executable, assets, session, save, size, seat)
                def completed_page(image):
                    return all(image.getpixel(point(size, x, .26)) == (36, 60, 64) for x in (.04, .96))

                def dugout_page(image, count):
                    y = point(size, 0., .34)[1]
                    tiles = row_runs(image, y, (36, 60, 64), size[0] // 35)
                    return (image.getpixel(point(size, .40, .85)) == (247, 232, 204)
                            and len(tiles) == count)

                capture_when(bounds, session / "completed.png", completed_page)
                for club, x, count in zip(clubs, (.175, .825), dugout_counts):
                    click(window, point(size, x, .724))
                    capture_when(bounds, session / f"{club}-dugout.png", partial(dugout_page, count=count))
                    click(window, point(size, .5, .87))
                    capture_when(bounds, session / f"after-{club}-dugout.png", completed_page)
                require(save.read_bytes() == final, "Reopening or reading the Dugouts changed the completed save")
                close(game, window)


def main():
    sizes = {f"{width}x{height}": (width, height) for width, height in (*SIZES, *WIDE_SIZES)}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path)
    parser.add_argument("--executable", type=Path)
    focused = parser.add_mutually_exclusive_group()
    focused.add_argument("--opening", action="store_true",
                         help="Exercise the opening desk, its inspections and the Visitor opener")
    focused.add_argument("--save-case", choices=SAVE_CASES, help="Exercise one Visitor Save case")
    focused.add_argument("--extra-inning", action="store_true", help="Exercise the first extra pair")
    focused.add_argument("--long-extra-inning", choices=LATE_EXTRA_CASES,
                         help="Replay the 7–7 refill, a later blind pinch hit, or the 16–14 finish")
    focused.add_argument("--earned-buy-round", action="store_true",
                         help="Replay and resume the seed-53 regulation Buy Round")
    focused.add_argument("--earned-buy-round-after-extras", action="store_true",
                         help="Replay and resume the seed-61 Buy Round after the 16–14 finish")
    parser.add_argument("--size", choices=sizes, action="append",
                        help="Client size for a focused case (default 1080x720). "
                             "Repeat it with --opening or --save-case to check several sizes on one build")
    parser.add_argument("--replay-from", type=Path, metavar="EVIDENCE",
                        help="Resume desktop verification from completed manager evidence")
    args = parser.parse_args()
    earned_buy = args.earned_buy_round or args.earned_buy_round_after_extras
    case = ("earned-buy-round-after-extras" if args.earned_buy_round_after_extras
            else "earned-buy-round" if args.earned_buy_round
            else f"long-extra-{args.long_extra_inning}" if args.long_extra_inning
            else "extra-inning" if args.extra_inning
            else "opening" if args.opening else args.save_case)
    if not case and (args.size or args.replay_from):
        parser.error("--size and --replay-from require a focused game-one case")
    chosen = tuple(sizes[name] for name in dict.fromkeys(args.size or ["1080x720"]))
    if len(chosen) > 1 and (args.replay_from or not (args.opening or args.save_case)):
        parser.error("Repeat --size only with --opening or --save-case, without --replay-from")
    size = chosen[0]
    largest = tuple(max(extent) for extent in zip(*chosen))
    minimum = max(largest, GAME_SIZE) if case else SIZES[-1]
    if args.long_extra_inning == "finish":
        minimum = (max(GAME_SIZE[0], 2 * size[0] + 32), max(size[1], GAME_SIZE[1]))
    check_display("scripts/native-buy-round --game-one", minimum)

    retained = args.replay_from / "baseball-highlights-unfolded" if args.replay_from else None
    if args.executable:
        source, origin = args.executable, f"supplied executable {args.executable.resolve()}"
    elif retained and retained.is_file():
        source, origin = retained, f"executable retained in {args.replay_from.resolve()}"
    else:
        # Name the checkout before Cargo reads it, so an edit during the build shows as uncommitted.
        origin = build_source()
        source = build()
    root = Path(tempfile.mkdtemp(prefix="baseball-native-game-one-"))
    print(f"Game one evidence {root}", flush=True)
    print(f"Built from {origin}", flush=True)
    (root / "source.txt").write_text(origin + "\n")
    # Cargo may replace its output during tests. Each replay owns the bytes it launches.
    executable = str(root / "baseball-highlights-unfolded")
    subprocess.run(["cp", "--reflink=auto", "--preserve=mode", "--", source, executable], check=True)
    assets = (args.assets or Path("local/issue-43/assets")).resolve()
    manifest = assets / "SHA256SUMS"
    retained_manifest = root / "assets.sha256"
    retained_manifest.write_bytes(manifest.read_bytes())
    digests = file_digest(executable), file_digest(retained_manifest)
    (root / "inputs.sha256").write_text(f"{digests[0]}  {executable}\n{digests[1]}  {manifest}\n")

    if args.replay_from:
        inputs = args.replay_from / "inputs.sha256"
        require(inputs.is_file(), f"Missing game-one input digests in {args.replay_from}")
        recorded = tuple(line.split("  ", 1)[0] for line in inputs.read_text().splitlines())
        require(recorded == digests,
                "Replay evidence requires the recorded executable and asset manifest. "
                "Run the case without --replay-from to record fresh manager evidence.")
    if args.opening:
        require(not args.replay_from, "The opening case records fresh manager evidence")
        # Seed 2 offers Derek Belanger (Average and PH) in slot 6, the longest
        # two-row symbol help (#98), at every size. The full route keeps seed 0.
        seed, visitor = 2, 1
        route = root / f"seed-{seed}"
        route.mkdir()
        trace = replay_managers(executable, assets, route, seed, 1 - visitor)
        for size in chosen:
            replay_desktop(executable, assets, root / f"{size[0]}x{size[1]}", size, visitor, 1 - visitor, trace, "sf")
    elif earned_buy:
        checkpoint = root / case
        width, height = size
        client = f"{width}x{height}"
        previous = None
        if args.replay_from:
            restore_save_checkpoint(args.replay_from / case, checkpoint, with_choices=True)
            previous = args.replay_from / client
        else:
            earned_buy_managers(executable, assets, checkpoint, after_extras=args.earned_buy_round_after_extras)
        earned_buy_desktop(executable, assets, root / client, size, checkpoint, previous,
                           after_extras=args.earned_buy_round_after_extras)
    elif args.long_extra_inning:
        checkpoint = root / case
        if args.replay_from:
            restore_save_checkpoint(args.replay_from / case, checkpoint,
                                    with_choices=args.long_extra_inning == "finish")
        else:
            checkpoint.mkdir()
            late_extra_managers(executable, assets, checkpoint, args.long_extra_inning)
        width, height = size
        late_extra_desktop(executable, assets, root / f"{width}x{height}", size, checkpoint,
                           args.long_extra_inning)
    elif args.extra_inning:
        checkpoint = root / case
        if args.replay_from:
            restore_save_checkpoint(args.replay_from / case, checkpoint)
        else:
            checkpoint.mkdir()
            extra_inning_managers(executable, assets, checkpoint)
        width, height = size
        extra_inning_desktop(executable, assets, root / f"{width}x{height}", size, checkpoint)
    elif args.replay_from:
        replay_save_case(executable, assets, root / case, args.replay_from, case, size)
    elif args.save_case:
        if case == "tie":
            pending = tied_regulation(executable, assets, root / "tied-regulation")
        else:
            regulation = root / "regulation"
            regulation.mkdir()
            _, _, pending = regulation_managers(executable, assets, regulation, None,
                                                 reserve=case == "on-deck")
        run_save_case(executable, assets, root / case, case, pending, chosen)
    else:
        play_game_one(executable, assets, root)
    require((file_digest(executable), file_digest(manifest)) == digests,
            "The executable and collection manifest must stay fixed throughout the replay")
    if case:
        label = ("Earned Buy Round" if earned_buy
                 else f"Long extra inning {args.long_extra_inning}" if args.long_extra_inning
                 else "Extra inning" if args.extra_inning
                 else "Opening desk" if args.opening else f"Visitor Save {case}")
        clients = ", ".join(f"{width}x{height}" for width, height in chosen)
        print(f"{label} matched the manager save at {clients}.")
    else:
        print("Both manager seats and the minimum, default and maximized desktop clients agreed.")


if __name__ == "__main__":
    main()
