//! `scripts/native-buy-round --full-market`: all sixty original Free Agents in the
//! Press Box, through the manager seat and the ordinary X11 window, a purchase whose
//! refill is beyond the old art set, and the refusal of a changed or missing card
//! collection.
//!
//! Python's `scripts/native_full_market.py`, readable at commit `ca9a65f`, defined what
//! is checked: each page's six offers at their printed names, prices and marks, each
//! native face against its audited front, Belanger's signing and Trout's same-slot
//! refill on page 2, the completed Buy Round, and the four collection refusals. The
//! face comparison, its size and its threshold are that route's; nothing comes from the
//! game's layout.
use crate::{
    buy_round::{SIZES, TITLE, Team, position},
    checks::{GOLD, pixel, round, scale},
    desktop::{self, GAME_SIZE},
    json::{at, list, text},
    market::{Band, CARD_BOXES, FaceBox, PAPER, annotation, card_boxes, marks},
    pillow::{mean_difference, resize_bilinear},
    run::{self, Inputs, Replay, Run, quit_all},
    seat::{self, ManagerSeat, Target, Transcript, truthy},
    signing::{choose_demotion, secondary_offer_faces},
    wait::{TIMEOUT, checked_after, found_after, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-buy-round --full-market";

/// The audited fronts, normalized, by identity in the audit's order.
pub type Fronts = Vec<(String, RgbImage)>;

/// One row of the printed audit: `identity`, `name`, `price` and `marks`.
type Print = HashMap<String, String>;

/// A column of the printed audit, failing as Python's `KeyError` did.
fn field<'a>(print: &'a Print, key: &str) -> Result<&'a str> {
    print
        .get(key)
        .map(String::as_str)
        .with_context(|| format!("The printed audit has no {key}"))
}

/// Python's `normalized`: the image resized to 36 × 50 with Pillow's bilinear filter.
pub fn normalized(image: &RgbImage) -> RgbImage {
    let whole = (0, 0, i64::from(image.width()), i64::from(image.height()));
    resize_bilinear(image, whole, (36, 50))
}

/// `assert_face`'s reading: the front closest to the face inside `face`, inset by
/// three pixels at 1080 × 720, and its mean difference. Ties go to the smaller
/// identity, as Python's `min` over `(difference, identity)` did.
pub fn closest<'a>(
    image: &RgbImage,
    face: FaceBox,
    fronts: &'a Fronts,
    scale: f64,
) -> Option<(f64, &'a str)> {
    let inset = round(3.0 * scale);
    let region = (
        face.left + inset,
        face.top + inset,
        face.right - inset,
        face.bottom - inset,
    );
    let actual = resize_bilinear(image, region, (36, 50));
    fronts
        .iter()
        .map(|(identity, front)| (mean_difference(&actual, front), identity.as_str()))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)))
}

/// Python's `assert_face`: the face must be `identity`'s front, closer than 18.
pub fn assert_face(
    image: &RgbImage,
    face: FaceBox,
    fronts: &Fronts,
    identity: &str,
    scale: f64,
) -> Result<()> {
    let (difference, found) = closest(image, face, fronts, scale).context("No audited fronts")?;
    ensure!(
        found == identity && difference < 18.0,
        "Expected native face {identity}, closest is {found} (difference {difference:.1})"
    );
    Ok(())
}

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    assets: PathBuf,
    #[arg(long)]
    printed_audit: PathBuf,
    #[arg(long)]
    provenance: PathBuf,
    /// Review page 2 through the end of buying
    #[arg(long)]
    smoke: bool,
    /// Use a specific built executable
    #[arg(long)]
    executable: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let prints = csv::Reader::from_path(&args.printed_audit)
        .with_context(|| format!("Cannot read {}", args.printed_audit.display()))?
        .deserialize()
        .collect::<Result<Vec<Print>, _>>()?;
    let assets = args
        .assets
        .canonicalize()
        .with_context(|| format!("Cannot find {}", args.assets.display()))?;
    let provenance: Value = serde_json::from_slice(&fs::read(&args.provenance)?)?;
    let identities = prints
        .iter()
        .map(|print| field(print, "identity"))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        identities
            == (61..=120)
                .map(|id| format!("FA-{id:03}"))
                .collect::<Vec<_>>(),
        "The printed audit must cover FA-061 through FA-120 in order"
    );
    let mut fronts = Fronts::new();
    for identity in identities {
        let recorded = at(&provenance, &format!("/{identity}"))?;
        let face = assets.join(text(recorded, "/face")?);
        ensure!(
            digest(&face)? == text(recorded, "/sha256")?,
            "The audit's front digest differs for {identity}"
        );
        let front = image::open(&face)
            .with_context(|| format!("Cannot read {}", face.display()))?
            .to_rgb8();
        fronts.push((identity.to_owned(), normalized(&front)));
    }

    let review_sizes = if args.smoke {
        [SIZES[0], GAME_SIZE]
    } else {
        SIZES
    };
    let audited = [
        assets.join("SHA256SUMS"),
        args.printed_audit.clone(),
        args.provenance.clone(),
    ];
    let replay = Replay {
        launcher: LAUNCHER,
        prefix: "baseball-full-market.",
        label: "Full market evidence in",
        executable: args.executable.as_deref(),
        assets: Some(&assets),
    };
    run::replay_on(replay, review_sizes[1], Inputs::Audited(&audited), |run| {
        if !args.smoke {
            let last_face = text(at(&provenance, "/FA-120")?, "/face")?;
            refuse_invalid_collections(run.executable, &assets, &run.evidence, last_face)?;
        }
        let pages = if args.smoke { 2..=2 } else { 1..=10 };
        for page in pages {
            let group = run.evidence.join(format!("page-{page}"));
            fs::create_dir(&group)?;
            let row = &prints[(page - 1) * 6..page * 6];
            let ready = review_manager(run, page, &group, row)?;
            let mut sizes = review_sizes.to_vec();
            if page == 2 && !args.smoke {
                sizes.push(GAME_SIZE);
            }
            for size in sizes {
                let case = group.join(format!("{}x{}", size.0, size.1));
                fs::create_dir(&case)?;
                let save = case.join("series.json");
                fs::copy(&ready, &save)?;
                let page = Page {
                    number: page,
                    prints: row,
                    fronts: &fronts,
                    refill: &prints[12],
                };
                review_window(run, &page, &save, &case, size)?;
            }
        }
        Ok(())
    })?;
    if args.smoke {
        println!("Verified six page-2 offers, the same-slot refill, and the completed Buy Round.");
    } else {
        println!(
            "Verified 60 Press Box faces, names and prices, same-slot refill, and collection refusals."
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// Python's `review_args(page)`: the launch mode that opens the Press Box at `page`,
/// one of the ten pages.
fn market_page(page: usize) -> [&'static str; 2] {
    const PAGES: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];
    ["--review-market", PAGES[page - 1]]
}

/// Python's `read_offer`: the offer in `slot` must be reachable at its printed name
/// and price, and pointing at it must read its printed marks without changing the
/// observation. Returns the offer's card.
fn read_offer(seat: &mut ManagerSeat, slot: usize, print: &Print) -> Result<Value> {
    let initial = seat.observe()?;
    let component = format!("inspect-slot-{slot}");
    let control = seat::first(&initial, &component, &["component"])?;
    let (identity, name, cost) = (
        field(print, "identity")?,
        field(print, "name")?,
        field(print, "price")?,
    );
    let reachable = match control {
        Some(control) => {
            truthy(at(control, "/on_screen")?)
                && *at(control, "/label")? == format!("Inspect {name}, ${cost}")
        }
        None => false,
    };
    ensure!(
        reachable,
        "{identity} must be reachable at its printed price in slot {slot}"
    );
    seat.point(seat::revision(&initial)?, &component)?;
    let inspected = seat.observe()?;
    let offer = list(&inspected, "/observation/offers")?
        .get(slot - 1)
        .context("The seat reported fewer offers")?;
    let reading = at(&inspected, "/table/market_inspection")?;
    ensure!(
        *at(offer, "/player/card/identity")? == identity
            && *at(offer, "/cost")? == cost.parse::<i64>()?
            && truthy(reading)
            && *at(reading, "/slot")? == slot
            && *at(reading, "/name")? == name
            && marks(reading)?
                == field(print, "marks")?
                    .split_whitespace()
                    .collect::<Vec<_>>()
            && at(&inspected, "/observation")? == at(&initial, "/observation")?,
        "{identity} inspection differs from its print"
    );
    Ok(at(offer, "/player/card")?.clone())
}

/// Python's `review_manager`: commit SF's choice to buy first on `page`, then read
/// all six offers. Returns the save the windows start from.
fn review_manager(run: &Run, page: usize, evidence: &Path, prints: &[Print]) -> Result<PathBuf> {
    let save = evidence.join("manager.json");
    let transcript = Transcript::create(&evidence.join("manager.jsonl"))?;
    let mut sf = run.open_seat_in(&market_page(page), &transcript, evidence, &save, "sf")?;
    sf.activate(Target::Choice("buy-first-sf"))?;
    let before = fs::read(&save)?;
    let mut instances = HashSet::new();
    for (slot, print) in prints.iter().enumerate() {
        let card = read_offer(&mut sf, slot + 1, print)?;
        instances.insert(at(&card, "/instance")?.to_string());
    }
    ensure!(
        instances.len() == 6 && fs::read(&save)? == before,
        "Inspection must preserve all six physical offers and the committed decision"
    );
    sf.quit()?;
    Ok(save)
}

/// Python's `finish_review`: reopen the refilled page-2 save in both seats, demote
/// SF's first eligible player, pass for both, and require legal rosters with the
/// refill still in slot four.
fn finish_review(
    run: &Run,
    evidence: &Path,
    starting_save: &Path,
    replacement: &Value,
    refill: &Print,
) -> Result<PathBuf> {
    let save = evidence.join("finished.json");
    fs::copy(starting_save, &save)?;
    let transcript = Transcript::create(&evidence.join("finish.jsonl"))?;
    let open = |team: &str| run.open_seat_in(&market_page(2), &transcript, evidence, &save, team);
    let (mut sf, mut ny) = (open("sf")?, open("ny")?);
    let pending = sf.observe()?;
    ensure!(
        at(&pending, "/observation/offers")? == at(&ny.observe()?, "/observation/offers")?,
        "Both restored seats must see the same six offers after the refill"
    );
    let card = read_offer(&mut sf, 4, refill)?;
    ensure!(
        card == *replacement,
        "Reopening must preserve the physical refill"
    );
    let eligible = list(&pending, "/observation/decision/eligible")?
        .first()
        .context("The seat reported no eligible demotion")?;
    choose_demotion(&mut sf, Team::Sf, &save, eligible, false, false)?;
    sf.activate(Target::Choice("pass"))?;
    ny.activate(Target::Choice("pass"))?;
    for seat in [&mut sf, &mut ny] {
        let reply = seat.observe()?;
        let view = at(&reply, "/observation")?;
        let actives = || -> Result<bool> {
            let actives = list(view, "/rosters")?
                .iter()
                .map(|club| at(club, "/active").cloned())
                .collect::<Result<Vec<_>>>()?;
            Ok(actives == [json!(15), json!(15)])
        };
        ensure!(
            at(view, "/decision")?.is_null()
                && view.get("next_game").is_none_or(Value::is_null)
                && actives()?,
            "Market review must end with legal rosters and no field-play control"
        );
        read_offer(seat, 4, refill)?;
    }
    quit_all(vec![sf, ny])?;
    Ok(save)
}

/// What one page's windows are checked against.
struct Page<'a> {
    number: usize,
    prints: &'a [Print],
    fronts: &'a Fronts,
    /// The audit's FA-073, which refills slot four on page 2.
    refill: &'a Print,
}

/// Python's `review_window`: each native face is its audited front and opens its
/// help on the pointer without committing; on page 2, Belanger's Sign control buys
/// him and Trout refills slot four. At 1280 × 800, the finished Buy Round reopens
/// with Trout still there.
fn review_window(
    run: &Run,
    page: &Page,
    save: &Path,
    evidence: &Path,
    size: (u32, u32),
) -> Result<()> {
    let (width, height) = size;
    let scale = scale(size);
    let mode = market_page(page.number);
    let log = evidence.join("desktop.log");
    let desktop = run.launch_in(&mode, TITLE, save, &log, "sf")?;
    desktop.resize_to(
        size,
        Some((0, 0)),
        &format!("a {width} × {height} X11 client"),
    )?;
    let corner = (i64::from(width) - 5, i64::from(height) - 5);
    desktop.move_pointer(corner)?;
    let frame = || desktop.frame(size);

    // Exempt: first render of a fresh window.
    let (rest, boxes) = wait_for("six native offer faces", TIMEOUT, || {
        let image = frame()?;
        Ok(card_boxes(&image).map(|boxes| (image, boxes)))
    })?;
    rest.save(evidence.join("six-offers.png"))?;
    let before = fs::read(save)?;
    ensure!(
        boxes.len() == page.prints.len(),
        "The page shows {} faces for {} audited offers",
        boxes.len(),
        page.prints.len()
    );
    for (&face, print) in boxes.iter().zip(page.prints) {
        let identity = field(print, "identity")?;
        assert_face(&rest, face, page.fronts, identity, scale)?;
        let unhovered = frame()?;
        desktop.move_pointer(face.center())?;
        let opened = checked_after(
            &format!("native inspection of {identity}"),
            &unhovered,
            TIMEOUT,
            frame,
            |image| {
                if pixel(image, face.top_center()) != Some(GOLD) {
                    Err("hover outline")
                } else if annotation(image, face, scale, PAPER, Band::HELP).is_none() {
                    Err("help")
                } else {
                    Ok(image.clone())
                }
            },
        )?;
        opened.save(evidence.join(format!("{identity}.png")))?;
    }
    ensure!(
        fs::read(save)? == before,
        "Native inspection committed a choice"
    );

    let refill = field(page.refill, "identity")?;
    let mut replacement = None;
    if page.number == 2 {
        // FA-070 costs $5 against SF's $6.
        let chosen = 3;
        let face = boxes[chosen];
        let unhovered = frame()?;
        desktop.move_pointer(face.center())?;
        let action = found_after(
            "Derek Belanger's Sign control",
            &unhovered,
            TIMEOUT,
            frame,
            |image| annotation(image, face, scale, GOLD, Band::ACTION),
        )?;
        let lineup = list(&position(save)?, "/clubs/0/lineup")?.clone();
        let row = list(&position(save)?, "/row")?.clone();
        let before_sign = frame()?;
        desktop.press_directly(action)?;
        wait_for("the native signing to commit", TIMEOUT, || {
            Ok((fs::read(save)? != before).then_some(()))
        })?;
        let signed = position(save)?;
        let signed_row = list(&signed, "/row")?;
        let refilled = signed_row
            .get(chosen)
            .context("The save reported no slot four")?;
        let bought = row.get(chosen).context("The save reported no slot four")?;
        let lineup = [lineup.as_slice(), std::slice::from_ref(bought)].concat();
        // Python's slices `[:3]` and `[4:]`, which stop at the end of a shorter row.
        let before_slot = |row: &[Value]| row[..chosen.min(row.len())].to_vec();
        let after_slot = |row: &[Value]| row[(chosen + 1).min(row.len())..].to_vec();
        ensure!(
            *list(&signed, "/clubs/0/lineup")? == lineup
                && before_slot(signed_row) == before_slot(&row)
                && after_slot(signed_row) == after_slot(&row)
                && *at(refilled, "/identity")? == "FA-073"
                && *at(&signed, "/balances")? == json!([1, 7])
                && list(&signed, "/free_agent_deck")?.len() == 53,
            "Belanger's signing must take $5 and refill only slot four with Dave Trout"
        );
        replacement = Some(refilled.clone());
        desktop.move_pointer(corner)?;
        let (image, offers) = found_after(
            "the six replenished offers during demotion",
            &before_sign,
            TIMEOUT,
            frame,
            |image| secondary_offer_faces(image, false).map(|offers| (image.clone(), offers)),
        )?;
        assert_face(&image, offers[chosen], page.fronts, refill, scale)?;
        image.save(evidence.join("same-slot-refill.png"))?;
    }
    desktop.close()?;

    if let Some(replacement) = replacement.filter(|_| size == GAME_SIZE) {
        let finished = finish_review(run, evidence, save, &replacement, page.refill)?;
        let log = evidence.join("finished-desktop.log");
        let desktop = run.launch_in(&mode, TITLE, &finished, &log, "sf")?;
        let path = evidence.join("buying-complete.png");
        // Exempt: first render of a fresh window.
        let image = desktop.capture_when(GAME_SIZE, &path, CARD_BOXES, None)?;
        let face = card_boxes(&image).context("Six framed faces must share one readable row")?[3];
        assert_face(&image, face, page.fronts, refill, scale)?;
        desktop.close()?;
    }
    Ok(())
}

/// A copy of the directory `from` at `to`, following links, as Python's
/// `shutil.copytree`.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// Python's `refuse_invalid_collections`: in a copy of the collection, a missing or
/// changed last face, a changed common back and a changed `SHA256SUMS` must each
/// make the game exit 1 with its diagnostic before it creates a save. Each refusal's
/// standard error is kept in the evidence root.
fn refuse_invalid_collections(
    executable: &Path,
    assets: &Path,
    evidence: &Path,
    last_face: &str,
) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("admission-")
        .rand_bytes(8)
        .tempdir_in(evidence)?;
    let bad = scratch.path().join("assets");
    copy_tree(assets, &bad)?;
    let save = scratch.path().join("refused.json");
    let common_back = "images/card-backs/backurl-omruwvLU2jpg.jpg";
    let first_page: &[&str] = &market_page(1);
    for (path, missing, diagnostic, options) in [
        (last_face, true, "FA-120", &[][..]),
        (last_face, false, "FA-120", first_page),
        (common_back, false, common_back, &[]),
        (
            "SHA256SUMS",
            false,
            "differs from the audited card collections",
            first_page,
        ),
    ] {
        let target = bad.join(path);
        let original = fs::read(&target)?;
        if missing {
            fs::remove_file(&target)?;
        } else {
            fs::write(&target, [&original[..], b"changed"].concat())?;
        }
        let mut command = Command::new(executable);
        command
            .arg("--assets")
            .arg(&bad)
            .arg("--save")
            .arg(&save)
            .args(options);
        let run = desktop::run(&mut command, Duration::from_secs(30))?;
        let stderr = String::from_utf8(run.stderr)?;
        ensure!(
            run.status.code() == Some(1) && stderr.contains(diagnostic) && !save.exists(),
            "Changed or missing {path} must be refused before creating a save: {stderr}"
        );
        let label = if missing { "missing" } else { "changed" };
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        fs::write(evidence.join(format!("{name}.{label}.log")), &stderr)?;
        fs::write(&target, &original)?;
    }
    Ok(())
}
