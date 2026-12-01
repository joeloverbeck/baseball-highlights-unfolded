//! `scripts/native-buy-round --full-market`: all sixty original Free Agents in the
//! Press Box, through the manager seat and the ordinary X11 window, a purchase whose
//! refill is beyond the old art set, and the refusal of a changed or missing card
//! collection.
//!
//! Ported from `scripts/native_full_market.py`, which defines what is checked: each
//! page's six offers at their printed names, prices and marks, each native face
//! against its audited front, Belanger's signing and Trout's same-slot refill on
//! page 2, the completed Buy Round, and the four collection refusals. The face
//! comparison, its size and its threshold are that route's; nothing comes from the
//! game's layout.
use crate::{
    buy_round::{Run, SIZES, TITLE, Team, at, list, position, quit_all},
    checks::{GOLD, pixel, round, scale},
    desktop::{self, GAME_SIZE, check_display},
    market::{Band, CARD_BOXES, FaceBox, PAPER, annotation, card_boxes},
    pillow::{mean_difference, resize_bilinear},
    seat::{self, ManagerSeat, Target, Transcript, truthy},
    signing::{choose_demotion, secondary_offer_faces},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_checked, wait_for},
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
use unfolded_seat_protocol::{Request, Status};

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

    let evidence = evidence_directory("baseball-full-market.")?;
    println!("Full market evidence in {}", evidence.display());
    let review_sizes = if args.smoke {
        [SIZES[0], GAME_SIZE]
    } else {
        SIZES
    };
    check_display(LAUNCHER, review_sizes[1])?;
    let executable = Executable::select(args.executable.as_deref(), None)?;
    executable.record(&evidence)?;
    let inputs = [
        executable.path.clone(),
        assets.join("SHA256SUMS"),
        args.printed_audit.clone(),
        args.provenance.clone(),
    ];
    let digests = inputs
        .iter()
        .map(|path| digest(path))
        .collect::<Result<Vec<_>>>()?;
    if !args.smoke {
        let last_face = text(at(&provenance, "/FA-120")?, "/face")?;
        refuse_invalid_collections(&executable.path, &assets, &evidence, last_face)?;
    }
    let run = Run {
        executable: &executable.path,
        assets: Some(&assets),
        evidence: evidence.clone(),
    };
    let pages = if args.smoke { 2..=2 } else { 1..=10 };
    for page in pages {
        let group = evidence.join(format!("page-{page}"));
        fs::create_dir(&group)?;
        let row = &prints[(page - 1) * 6..page * 6];
        let ready = review_manager(&run, page, &group, row)?;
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
            review_window(&run, &page, &save, &case, size)?;
        }
    }
    ensure!(
        inputs
            .iter()
            .map(|path| digest(path))
            .collect::<Result<Vec<_>>>()?
            == digests,
        "An audited input changed during the replay"
    );
    let lines: String = inputs
        .iter()
        .zip(&digests)
        .map(|(path, digest)| format!("{digest}  {}\n", path.display()))
        .collect();
    fs::write(evidence.join("inputs.sha256"), lines)?;
    if args.smoke {
        println!("Verified six page-2 offers, the same-slot refill, and the completed Buy Round.");
    } else {
        println!(
            "Verified 60 Press Box faces, names and prices, same-slot refill, and collection refusals."
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn text<'a>(value: &'a Value, pointer: &str) -> Result<&'a str> {
    at(value, pointer)?
        .as_str()
        .with_context(|| format!("The seat or save reported no text at {pointer}"))
}

/// Python's `review_args(page)`: the launch mode that opens the Press Box at `page`.
fn review(page: usize) -> [String; 2] {
    ["--review-market".to_owned(), page.to_string()]
}

fn mode(review: &[String; 2]) -> [&str; 2] {
    [&review[0], &review[1]]
}

/// Python's `read_offer`: the offer in `slot` must be reachable at its printed name
/// and price, and pointing at it must read its printed marks without changing the
/// observation. Returns the offer's card.
fn read_offer(seat: &mut ManagerSeat, slot: usize, print: &Print) -> Result<Value> {
    let initial = seat.observe()?;
    let component = format!("inspect-slot-{slot}");
    let mut control = None;
    for row in seat::listed(&initial)? {
        if *at(row, "/component")? == component.as_str() {
            control = Some(row);
            break;
        }
    }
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
    seat.request(
        &Request::Point {
            revision: seat::revision(&initial)?,
            component: Some(component),
            choice: None,
        },
        Status::Pointed,
    )?;
    let inspected = seat.observe()?;
    let offer = list(&inspected, "/observation/offers")?
        .get(slot - 1)
        .context("The seat reported fewer offers")?;
    let reading = at(&inspected, "/table/market_inspection")?;
    let marks = || -> Result<bool> {
        let shown = list(reading, "/symbols")?
            .iter()
            .map(|symbol| at(symbol, "/mark").cloned())
            .collect::<Result<Vec<_>>>()?;
        let printed: Vec<_> = field(print, "marks")?
            .split_whitespace()
            .map(|m| json!(m))
            .collect();
        Ok(shown == printed)
    };
    ensure!(
        *at(offer, "/player/card/identity")? == identity
            && *at(offer, "/cost")? == cost.parse::<i64>()?
            && truthy(reading)
            && *at(reading, "/slot")? == slot
            && *at(reading, "/name")? == name
            && marks()?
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
    let review = review(page);
    let mut sf = run.open_seat_in(&mode(&review), &transcript, evidence, &save, "sf")?;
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
    let review = review(2);
    let transcript = Transcript::create(&evidence.join("finish.jsonl"))?;
    let open = |team: &str| run.open_seat_in(&mode(&review), &transcript, evidence, &save, team);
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
    let review = review(page.number);
    let log = evidence.join("desktop.log");
    let desktop = run.launch_in(&mode(&review), TITLE, save, &log, "sf")?;
    desktop.resize_to(
        size,
        Some((0, 0)),
        &format!("a {width} × {height} X11 client"),
    )?;
    let corner = (i64::from(width) - 5, i64::from(height) - 5);
    desktop.move_pointer(corner)?;
    let frame = || desktop.frame(size);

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
        desktop.move_pointer(face.center())?;
        let opened = wait_checked(&format!("native inspection of {identity}"), TIMEOUT, || {
            let image = frame()?;
            Ok(if pixel(&image, face.top_center()) != Some(GOLD) {
                Err("hover outline")
            } else if annotation(&image, face, scale, PAPER, Band::HELP).is_none() {
                Err("help")
            } else {
                Ok(image)
            })
        })?;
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
        desktop.move_pointer(face.center())?;
        let action = wait_for("Derek Belanger's Sign control", TIMEOUT, || {
            Ok(annotation(&frame()?, face, scale, GOLD, Band::ACTION))
        })?;
        let lineup = list(&position(save)?, "/clubs/0/lineup")?.clone();
        let row = list(&position(save)?, "/row")?.clone();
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
        let (image, offers) = wait_for(
            "the six replenished offers during demotion",
            TIMEOUT,
            || {
                let image = frame()?;
                Ok(secondary_offer_faces(&image).map(|offers| (image, offers)))
            },
        )?;
        assert_face(&image, offers[chosen], page.fronts, refill, scale)?;
        image.save(evidence.join("same-slot-refill.png"))?;
    }
    desktop.close()?;

    if let Some(replacement) = replacement.filter(|_| size == GAME_SIZE) {
        let finished = finish_review(run, evidence, save, &replacement, page.refill)?;
        let log = evidence.join("finished-desktop.log");
        let desktop = run.launch_in(&mode(&review), TITLE, &finished, &log, "sf")?;
        let path = evidence.join("buying-complete.png");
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
    let first_page = review(1);
    let first_page: &[&str] = &mode(&first_page);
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
