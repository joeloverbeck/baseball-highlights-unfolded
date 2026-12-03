mod tabletop;

use baseball_highlights_unfolded::{
    BuyRoundFixture, Game, GloveReview, MarketPage, Seat, assets::Collection,
};
use std::{env, path::PathBuf, process::ExitCode};

const USAGE: &str = "Usage: baseball-highlights-unfolded [--assets DIRECTORY] [--save FILE] [--recover-from ORIGINAL] [--seed N | --review-buy-round | --review-glove | --review-glove-rulebook | --review-market PAGE] [--seat sf|ny | --agent-seat sf|ny]";

#[derive(Clone, Copy, Default)]
enum Launch {
    #[default]
    GameOne,
    BuyRound,
    Glove(GloveReview),
    Market(MarketPage),
}

fn run() -> Result<(), String> {
    let mut assets = None;
    let mut save = None;
    let mut recover_from = None;
    let mut agent = None;
    let mut desktop_seat = None;
    let mut launch = Launch::GameOne;
    let mut seed = None;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--assets") => assets = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            Some("--save") => save = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            Some("--recover-from") if recover_from.is_none() => {
                recover_from = Some(PathBuf::from(
                    args.next()
                        .ok_or("--recover-from requires the original save path.")?,
                ));
            }
            Some("--seed") if seed.is_none() => {
                seed = Some(
                    args.next()
                        .and_then(|seed| seed.to_str()?.parse::<u64>().ok())
                        .ok_or("--seed requires an unsigned 64-bit integer.")?,
                );
            }
            Some("--review-buy-round") if matches!(launch, Launch::GameOne) => {
                launch = Launch::BuyRound;
            }
            Some("--review-glove") if matches!(launch, Launch::GameOne) => {
                launch = Launch::Glove(GloveReview::Maris);
            }
            Some("--review-glove-rulebook") if matches!(launch, Launch::GameOne) => {
                launch = Launch::Glove(GloveReview::Rulebook);
            }
            Some("--review-market") if matches!(launch, Launch::GameOne) => {
                let page = args
                    .next()
                    .and_then(|page| page.to_str()?.parse::<u8>().ok());
                launch = Launch::Market(MarketPage::try_from(page.unwrap_or(0))?);
            }
            Some("--seat" | "--agent-seat") => {
                if desktop_seat.is_some() || agent.is_some() {
                    return Err(USAGE.into());
                }
                let seat = match args.next().as_deref().and_then(|seat| seat.to_str()) {
                    Some("sf") => Seat::SanFrancisco,
                    Some("ny") => Seat::NewYork,
                    _ => return Err(USAGE.into()),
                };
                if arg == "--seat" {
                    desktop_seat = Some(seat);
                } else {
                    agent = Some(seat);
                }
            }
            Some("--help" | "-h") => {
                println!("{USAGE}\nRecover ORIGINAL.previous into an unused --save FILE.");
                return Ok(());
            }
            _ => return Err(USAGE.into()),
        }
    }
    if matches!(launch, Launch::Market(_)) && save.is_none() {
        return Err("--review-market requires --save FILE.".into());
    }
    if seed.is_some() && (!matches!(launch, Launch::GameOne) || recover_from.is_some()) {
        return Err("--seed applies to starting or reopening game one.".into());
    }
    if recover_from.is_some() && save.is_none() {
        return Err("--recover-from requires --save FILE with an unused path.".into());
    }
    let home = || {
        env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("Set HOME or supply --assets and --save.")
    };
    let staged = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("local/issue-43/assets");
    let assets = match assets {
        Some(path) => path,
        None if matches!(launch, Launch::GameOne) && staged.is_dir() => staged,
        None => home()?.join("Pictures/Baseball Highlights: 2045 Recovered"),
    };
    let save = match save {
        Some(path) => path,
        None => {
            let state = match env::var_os("XDG_STATE_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                Some(path) => path,
                None => home()?.join(".local/state"),
            };
            let filename = match launch {
                Launch::GameOne => "expert-game-one.json",
                Launch::BuyRound => "expert-buy-round.json",
                Launch::Glove(GloveReview::Rulebook) => "glove-review-rulebook.json",
                Launch::Glove(_) => "glove-review.json",
                Launch::Market(_) => unreachable!("market review requires an explicit save"),
            };
            state.join("baseball-highlights-unfolded").join(filename)
        }
    };
    let collection = Collection::open(&assets)?;
    let requested_review = match launch {
        Launch::Glove(review) => Some(review),
        _ => None,
    };
    let full_market = matches!(launch, Launch::GameOne | Launch::Market(_));
    let art = tabletop::Art::load(&collection, requested_review, full_market)?;
    let game = if let Some(original) = recover_from {
        let recovered = match launch {
            Launch::GameOne => Game::recover_game_one(&original, save),
            Launch::Market(page) => Game::recover_market_review(&original, save, page),
            Launch::BuyRound | Launch::Glove(_) => Game::recover(&original, save, requested_review),
        };
        recovered.map_err(|error| {
            format!(
                "Could not recover the previous committed record for {}. {error}",
                original.display()
            )
        })?
    } else {
        match launch {
            Launch::GameOne => Game::open_game_one(save, seed),
            Launch::Glove(review) => Game::open_glove_review(save, review),
            Launch::Market(page) => {
                Game::open_buy_round_fixture(save, BuyRoundFixture::MarketReview { page })
            }
            Launch::BuyRound => Game::open(save),
        }
        .map_err(|error| {
            format!("{error} To start a fresh series, use --save FILE with an unused path.")
        })?
    };
    if let Some(seat) = agent {
        tabletop::serve(game, seat, art)
    } else {
        tabletop::run(game, desktop_seat.unwrap_or(Seat::SanFrancisco), art)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
