mod tabletop;

use baseball_highlights_unfolded::{
    BuyRoundFixture, Game, GloveReview, MarketPage, Seat,
    assets::Collection,
    manager::{CHOICE_CLIENT, ManagerBinding, ManagerFolders, TALK_CLIENT, companion_path},
};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};

const DEFAULT_MANAGER_NAME: &str = "Casey Stengel";
const TABLE_TALK_CLIENT: &str = "baseball-table-talk";

const USAGE: &str = "Usage: baseball-highlights-unfolded [--assets DIRECTORY] [--save FILE] [--recover-from ORIGINAL] [--seed N | --review-buy-round | --review-glove | --review-glove-rulebook | --review-market PAGE] [--seat sf|ny | --agent-seat sf|ny] [--opponent codex [--manager-name NAME] [--socket-dir DIR]] [--manager-dir DIR] [--install-manager-folders]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Launch {
    #[default]
    GameOne,
    BuyRound,
    Glove(GloveReview),
    Market(MarketPage),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct CliOptions {
    help: bool,
    assets: Option<PathBuf>,
    save: Option<PathBuf>,
    recover_from: Option<PathBuf>,
    agent: Option<Seat>,
    desktop_seat: Option<Seat>,
    launch: Launch,
    seed: Option<u64>,
    opponent: Option<String>,
    manager_name: Option<String>,
    socket_dir: Option<PathBuf>,
    manager_dir: Option<PathBuf>,
    install_manager_folders: bool,
}

impl CliOptions {
    fn parse(raw_args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut opts = Self::default();
        let mut args = raw_args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--assets") => opts.assets = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
                Some("--save") => opts.save = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
                Some("--recover-from") if opts.recover_from.is_none() => {
                    opts.recover_from = Some(PathBuf::from(
                        args.next()
                            .ok_or("--recover-from requires the original save path.")?,
                    ));
                }
                Some("--seed") if opts.seed.is_none() => {
                    opts.seed = Some(
                        args.next()
                            .and_then(|seed| seed.to_str()?.parse::<u64>().ok())
                            .ok_or("--seed requires an unsigned 64-bit integer.")?,
                    );
                }
                Some("--review-buy-round") if matches!(opts.launch, Launch::GameOne) => {
                    opts.launch = Launch::BuyRound;
                }
                Some("--review-glove") if matches!(opts.launch, Launch::GameOne) => {
                    opts.launch = Launch::Glove(GloveReview::Maris);
                }
                Some("--review-glove-rulebook") if matches!(opts.launch, Launch::GameOne) => {
                    opts.launch = Launch::Glove(GloveReview::Rulebook);
                }
                Some("--review-market") if matches!(opts.launch, Launch::GameOne) => {
                    let page = args
                        .next()
                        .and_then(|page| page.to_str()?.parse::<u8>().ok());
                    opts.launch = Launch::Market(MarketPage::try_from(page.unwrap_or(0))?);
                }
                Some("--seat" | "--agent-seat") => {
                    if opts.desktop_seat.is_some() || opts.agent.is_some() {
                        return Err(USAGE.into());
                    }
                    let seat = match args.next().as_deref().and_then(|seat| seat.to_str()) {
                        Some("sf") => Seat::SanFrancisco,
                        Some("ny") => Seat::NewYork,
                        _ => return Err(USAGE.into()),
                    };
                    if arg == "--seat" {
                        opts.desktop_seat = Some(seat);
                    } else {
                        opts.agent = Some(seat);
                    }
                }
                Some("--opponent") if opts.opponent.is_none() => {
                    let provider = args
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or("--opponent requires a provider name (supported: codex).")?;
                    if provider != "codex" {
                        return Err(format!(
                            "Unsupported opponent provider '{provider}'; supported: codex."
                        ));
                    }
                    opts.opponent = Some(provider);
                }
                Some("--manager-name") if opts.manager_name.is_none() => {
                    let name = args
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or("--manager-name requires a non-empty name.")?;
                    if name.trim().is_empty() {
                        return Err("--manager-name requires a non-empty name.".into());
                    }
                    opts.manager_name = Some(name);
                }
                Some("--socket-dir") if opts.socket_dir.is_none() => {
                    opts.socket_dir = Some(PathBuf::from(
                        args.next()
                            .ok_or("--socket-dir requires a directory path.")?,
                    ));
                }
                Some("--manager-dir") if opts.manager_dir.is_none() => {
                    opts.manager_dir = Some(PathBuf::from(
                        args.next()
                            .ok_or("--manager-dir requires a directory path.")?,
                    ));
                }
                Some("--install-manager-folders") => {
                    opts.install_manager_folders = true;
                }
                Some("--help" | "-h") => {
                    opts.help = true;
                    return Ok(opts);
                }
                _ => return Err(USAGE.into()),
            }
        }
        opts.validate()?;
        Ok(opts)
    }

    fn validate(&self) -> Result<(), String> {
        if matches!(self.launch, Launch::Market(_)) && self.save.is_none() {
            return Err("--review-market requires --save FILE.".into());
        }
        if self.seed.is_some()
            && (!matches!(self.launch, Launch::GameOne) || self.recover_from.is_some())
        {
            return Err("--seed applies to starting or reopening game one.".into());
        }
        if self.recover_from.is_some() && self.save.is_none() {
            return Err("--recover-from requires --save FILE with an unused path.".into());
        }
        if self.opponent.is_some() && !matches!(self.launch, Launch::GameOne) {
            return Err("--opponent only applies to launching Game One.".into());
        }
        if self.manager_name.is_some() && self.opponent.is_none() {
            return Err("--manager-name requires --opponent codex.".into());
        }
        if self.socket_dir.is_some() && self.opponent.is_none() {
            return Err("--socket-dir requires --opponent codex.".into());
        }
        Ok(())
    }

    fn is_install_only(&self) -> bool {
        self.install_manager_folders
            && self.opponent.is_none()
            && self.save.is_none()
            && self.recover_from.is_none()
            && self.seed.is_none()
            && self.desktop_seat.is_none()
            && self.agent.is_none()
            && self.assets.is_none()
            && matches!(self.launch, Launch::GameOne)
    }
}

fn seat_flag(seat: Seat) -> &'static str {
    match seat {
        Seat::SanFrancisco => "sf",
        Seat::NewYork => "ny",
    }
}

fn default_socket_dir(series: &str) -> PathBuf {
    let runtime_root = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    runtime_root
        .join("baseball-highlights-unfolded")
        .join(series)
}

fn sibling_binary(name: &str) -> Result<PathBuf, String> {
    let current = env::current_exe()
        .map_err(|error| format!("Could not locate running executable: {error}"))?;
    let dir = current
        .parent()
        .ok_or_else(|| format!("Executable {} has no parent directory.", current.display()))?;
    let candidate = dir.join(name);
    if candidate.is_file() {
        Ok(candidate)
    } else {
        Err(format!(
            "Could not find {name} beside {} (expected {}). Build it with: cargo build --bin {CHOICE_CLIENT} --bin {TALK_CLIENT} --bin {TABLE_TALK_CLIENT}",
            current.display(),
            candidate.display()
        ))
    }
}

fn install_folders(manager_dir: Option<&Path>) -> Result<ManagerFolders, String> {
    let folders = match manager_dir {
        Some(dir) => ManagerFolders::at(dir),
        None => ManagerFolders::default_root()?,
    };
    let built_choice = sibling_binary(CHOICE_CLIENT)?;
    let built_talk = sibling_binary(TALK_CLIENT)?;
    folders.install(&built_choice, &built_talk)?;
    Ok(folders)
}

fn format_startup_banner(
    save_path: &Path,
    series: &str,
    human_seat: Seat,
    binding: &ManagerBinding,
    config: &tabletop::ManagerConfig,
    folders: &ManagerFolders,
    table_talk_bin: &Path,
    custom_socket_dir: Option<&Path>,
    custom_manager_name: Option<&str>,
    custom_manager_dir: Option<&Path>,
) -> String {
    let human_flag = seat_flag(human_seat);
    let opp_flag = seat_flag(binding.club);
    let mut reopen = format!(
        "baseball-highlights-unfolded --save {} --seat {} --opponent {}",
        save_path.display(),
        human_flag,
        binding.provider
    );
    if let Some(name) = custom_manager_name {
        reopen.push_str(&format!(" --manager-name \"{name}\""));
    }
    if let Some(dir) = custom_socket_dir {
        reopen.push_str(&format!(" --socket-dir {}", dir.display()));
    }
    if let Some(dir) = custom_manager_dir {
        reopen.push_str(&format!(" --manager-dir {}", dir.display()));
    }

    format!(
        "\
=== Opposing Manager Ready ({provider}) ===
Save:            {save}
Companion:       {companion}
Series:          {series}
Human club:      {human_abbr}
Opponent club:   {opp_abbr} ({manager_name}, provider: {provider})

Guided Join 1 (Choice role):
  Codex folder:  {choice_codex}
  Join command:  {choice_client} --socket {choice_sock} join {opp_flag}

Guided Join 2 (Public Talk role):
  Codex folder:  {talk_codex}
  Join command:  {talk_client} --socket {talk_sock} join

Terminal Talk (owner public baseline):
  Status:        {table_talk} --socket {human_sock} status
  Say:           {table_talk} --socket {human_sock} say -- \"Your message\"
  Wait reply:    {table_talk} --socket {human_sock} wait-reply <EXCHANGE_ID>
  Transcript:    {table_talk} --socket {human_sock} transcript

Documented Return (reopen after restart):
  {reopen}
==========================================",
        provider = binding.provider,
        save = save_path.display(),
        companion = config.companion_path.display(),
        series = series,
        human_abbr = human_seat.abbreviation(),
        opp_abbr = binding.club.abbreviation(),
        manager_name = binding.name,
        choice_codex = folders.choice_codex().display(),
        choice_client = folders.choice_client().display(),
        choice_sock = config.choice_socket.display(),
        opp_flag = opp_flag,
        talk_codex = folders.talk_codex().display(),
        talk_client = folders.talk_client().display(),
        talk_sock = config.talk_socket.display(),
        table_talk = table_talk_bin.display(),
        human_sock = config.human_talk_socket.display(),
        reopen = reopen,
    )
}

fn run() -> Result<(), String> {
    let opts = CliOptions::parse(env::args_os().skip(1))?;
    if opts.help {
        println!("{USAGE}\nRecover ORIGINAL.previous into an unused --save FILE.");
        return Ok(());
    }
    if opts.is_install_only() {
        let folders = install_folders(opts.manager_dir.as_deref())?;
        println!(
            "Installed opposing-manager folders under {}:",
            folders.root().display()
        );
        println!(
            "  Choice Codex folder: {}",
            folders.choice_codex().display()
        );
        println!(
            "  Choice client:       {}",
            folders.choice_client().display()
        );
        println!("  Talk Codex folder:   {}", folders.talk_codex().display());
        println!("  Talk client:         {}", folders.talk_client().display());
        return Ok(());
    }
    let installed_folders = if opts.install_manager_folders {
        Some(install_folders(opts.manager_dir.as_deref())?)
    } else {
        None
    };

    let home = || {
        env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("Set HOME or supply --assets and --save.")
    };
    let staged = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("local/issue-43/assets");
    let assets = match opts.assets {
        Some(path) => path,
        None if matches!(opts.launch, Launch::GameOne) && staged.is_dir() => staged,
        None => home()?.join("Pictures/Baseball Highlights: 2045 Recovered"),
    };
    let save = match opts.save {
        Some(path) => path,
        None => {
            let state = match env::var_os("XDG_STATE_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                Some(path) => path,
                None => home()?.join(".local/state"),
            };
            let filename = match opts.launch {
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
    let requested_review = match opts.launch {
        Launch::Glove(review) => Some(review),
        _ => None,
    };
    let full_market = matches!(opts.launch, Launch::GameOne | Launch::Market(_));
    let art = tabletop::Art::load(&collection, requested_review, full_market)?;
    let game = if let Some(original) = opts.recover_from {
        let recovered = match opts.launch {
            Launch::GameOne => Game::recover_game_one(&original, &save),
            Launch::Market(page) => Game::recover_market_review(&original, &save, page),
            Launch::BuyRound | Launch::Glove(_) => {
                Game::recover(&original, &save, requested_review)
            }
        };
        recovered.map_err(|error| {
            format!(
                "Could not recover the previous committed record for {}. {error}",
                original.display()
            )
        })?
    } else {
        match opts.launch {
            Launch::GameOne => Game::open_game_one(&save, opts.seed),
            Launch::Glove(review) => Game::open_glove_review(&save, review),
            Launch::Market(page) => {
                Game::open_buy_round_fixture(&save, BuyRoundFixture::MarketReview { page })
            }
            Launch::BuyRound => Game::open(&save),
        }
        .map_err(|error| {
            format!("{error} To start a fresh series, use --save FILE with an unused path.")
        })?
    };

    let active_seat = opts
        .agent
        .or(opts.desktop_seat)
        .unwrap_or(Seat::SanFrancisco);
    let manager_launch = if let Some(provider) = opts.opponent {
        let folders = match installed_folders {
            Some(folders) => folders,
            None => match opts.manager_dir.as_deref() {
                Some(dir) => ManagerFolders::at(dir),
                None => ManagerFolders::default_root()?,
            },
        };
        let series = game.observe(active_seat).series;
        let socket_dir = opts
            .socket_dir
            .clone()
            .unwrap_or_else(|| default_socket_dir(&series));
        let binding = ManagerBinding {
            club: active_seat.opponent(),
            name: opts
                .manager_name
                .clone()
                .unwrap_or_else(|| DEFAULT_MANAGER_NAME.to_owned()),
            provider,
        };
        let config = tabletop::ManagerConfig {
            choice_socket: socket_dir.join("choice.sock"),
            talk_socket: socket_dir.join("talk.sock"),
            human_talk_socket: socket_dir.join("human-talk.sock"),
            companion_path: companion_path(&save),
            binding: binding.clone(),
        };
        let table_talk_bin =
            sibling_binary(TABLE_TALK_CLIENT).unwrap_or_else(|_| PathBuf::from(TABLE_TALK_CLIENT));
        let banner = format_startup_banner(
            &save,
            &series,
            active_seat,
            &binding,
            &config,
            &folders,
            &table_talk_bin,
            opts.socket_dir.as_deref(),
            opts.manager_name.as_deref(),
            opts.manager_dir.as_deref(),
        );
        Some(tabletop::ManagerLaunch { config, banner })
    } else {
        None
    };

    if let Some(seat) = opts.agent {
        tabletop::serve(game, seat, art, manager_launch)
    } else {
        tabletop::run(game, active_seat, art, manager_launch)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<CliOptions, String> {
        CliOptions::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn cli_keeps_incumbent_flags_opt_in_and_validates_opponent_options() {
        let plain = parse(&["--seat", "ny", "--save", "/tmp/a.json"]).unwrap();
        assert_eq!(plain.desktop_seat, Some(Seat::NewYork));
        assert_eq!(plain.opponent, None);
        assert!(!plain.is_install_only());

        let codex = parse(&[
            "--save",
            "/tmp/s.json",
            "--seat",
            "sf",
            "--opponent",
            "codex",
            "--manager-name",
            "Casey Stengel",
            "--socket-dir",
            "/tmp/socks",
            "--manager-dir",
            "/tmp/mgr",
            "--install-manager-folders",
        ])
        .unwrap();
        assert_eq!(codex.opponent.as_deref(), Some("codex"));
        assert_eq!(codex.manager_name.as_deref(), Some("Casey Stengel"));
        assert_eq!(codex.socket_dir.as_deref(), Some(Path::new("/tmp/socks")));
        assert_eq!(codex.manager_dir.as_deref(), Some(Path::new("/tmp/mgr")));
        assert!(codex.install_manager_folders);
        assert!(!codex.is_install_only());

        let install_only =
            parse(&["--install-manager-folders", "--manager-dir", "/tmp/mgr"]).unwrap();
        assert!(install_only.is_install_only());

        // Unknown provider is refused clearly.
        let bad_provider = parse(&["--opponent", "unknown-bot"]).unwrap_err();
        assert!(bad_provider.contains("Unsupported opponent provider"));

        // Opponent flags require --opponent codex.
        assert!(parse(&["--manager-name", "Casey"]).is_err());
        assert!(parse(&["--socket-dir", "/tmp/socks"]).is_err());

        // --opponent only applies to Game One.
        assert!(parse(&["--review-buy-round", "--opponent", "codex"]).is_err());
        assert!(parse(&["--opponent", "codex", "--manager-name", "   "]).is_err());
    }

    #[test]
    fn startup_banner_names_both_guided_joins_terminal_talk_and_reopen_command() {
        let folders = ManagerFolders::at("/tmp/mgr-test");
        let save = PathBuf::from("/tmp/series-1.json");
        let binding = ManagerBinding {
            club: Seat::NewYork,
            name: "Casey Stengel".into(),
            provider: "codex".into(),
        };
        let config = tabletop::ManagerConfig {
            choice_socket: PathBuf::from("/tmp/socks/choice.sock"),
            talk_socket: PathBuf::from("/tmp/socks/talk.sock"),
            human_talk_socket: PathBuf::from("/tmp/socks/human-talk.sock"),
            companion_path: companion_path(&save),
            binding: binding.clone(),
        };
        let banner = format_startup_banner(
            &save,
            "0123456789abcdef0123456789abcdef",
            Seat::SanFrancisco,
            &binding,
            &config,
            &folders,
            Path::new("/tmp/bin/baseball-table-talk"),
            Some(Path::new("/tmp/socks")),
            None,
            Some(Path::new("/tmp/mgr-test")),
        );
        assert!(banner.contains("/tmp/mgr-test/choice/codex"));
        assert!(banner.contains("/tmp/mgr-test/choice/bin/baseball-manager-choice --socket /tmp/socks/choice.sock join ny"));
        assert!(banner.contains("/tmp/mgr-test/talk/codex"));
        assert!(banner.contains(
            "/tmp/mgr-test/talk/bin/baseball-manager-talk --socket /tmp/socks/talk.sock join"
        ));
        assert!(
            banner.contains(
                "/tmp/bin/baseball-table-talk --socket /tmp/socks/human-talk.sock status"
            )
        );
        assert!(banner.contains("--save /tmp/series-1.json --seat sf --opponent codex --socket-dir /tmp/socks --manager-dir /tmp/mgr-test"));
    }
}
