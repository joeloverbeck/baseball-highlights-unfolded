mod tabletop;

use baseball_highlights_unfolded::{
    BuyRoundFixture, Game, GloveReview, MarketPage, Seat,
    assets::Collection,
    manager::{
        CHOICE_CLIENT, CompanionStore, ManagerBinding, ManagerFolders, TALK_CLIENT, companion_path,
    },
};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};

const DEFAULT_MANAGER_NAME: &str = "Casey Stengel";
const TABLE_TALK_CLIENT: &str = "baseball-table-talk";
const CODEX_LAUNCH_CMD: &str = "codex -m gpt-6.2-sol";

const USAGE: &str = "Usage: baseball-highlights-unfolded [--assets DIRECTORY] [--save FILE] [--recover-from ORIGINAL] [--seed N | --review-buy-round | --review-glove | --review-glove-rulebook | --review-market PAGE] [--seat sf|ny | --agent-seat sf|ny] [--opponent codex [--manager-name NAME] [--socket-dir DIR]] [--manager-dir DIR] [--install-manager-folders]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Launch {
    #[default]
    GameOne,
    BuyRound,
    Glove(GloveReview),
    Market(MarketPage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpponentProvider {
    Codex,
}

impl OpponentProvider {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "codex" => Ok(Self::Codex),
            other => Err(format!(
                "Unsupported opponent provider '{other}'; supported: codex."
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
        }
    }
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
    opponent: Option<OpponentProvider>,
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
                    let raw = args
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or("--opponent requires a provider name (supported: codex).")?;
                    opts.opponent = Some(OpponentProvider::parse(&raw)?);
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
        if self.agent.is_some() && self.opponent.is_some() {
            return Err("--agent-seat cannot be combined with --opponent.".into());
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
        if self.manager_dir.is_some() && self.opponent.is_none() && !self.install_manager_folders {
            return Err(
                "--manager-dir requires --opponent codex or --install-manager-folders.".into(),
            );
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

struct BannerContext {
    save_path: PathBuf,
    series: String,
    human_seat: Seat,
    folders: ManagerFolders,
    table_talk_bin: PathBuf,
    custom_assets: Option<PathBuf>,
    custom_socket_dir: Option<PathBuf>,
    custom_manager_dir: Option<PathBuf>,
}

fn format_startup_banner(ctx: &BannerContext, config: &tabletop::ManagerConfig) -> String {
    let binding = &config.binding;
    let human_flag = seat_flag(ctx.human_seat);
    let opp_flag = seat_flag(binding.club);
    let mut reopen = String::from("baseball-highlights-unfolded");
    if let Some(assets) = &ctx.custom_assets {
        reopen.push_str(&format!(" --assets {}", assets.display()));
    }
    reopen.push_str(&format!(
        " --save {} --seat {} --opponent {}",
        ctx.save_path.display(),
        human_flag,
        binding.provider
    ));
    if binding.name != DEFAULT_MANAGER_NAME {
        reopen.push_str(&format!(" --manager-name \"{}\"", binding.name));
    }
    if let Some(dir) = &ctx.custom_socket_dir {
        reopen.push_str(&format!(" --socket-dir {}", dir.display()));
    }
    if let Some(dir) = &ctx.custom_manager_dir {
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

Guided Join 1 (Choice role - Terminal 1):
  1. In bash:           cd \"{choice_codex}\" && {codex_cmd}
  2. Paste into Codex:  {choice_client} --socket {choice_sock} join {opp_flag}

Guided Join 2 (Public Talk role - Terminal 2):
  1. In bash:           cd \"{talk_codex}\" && {codex_cmd}
  2. Paste into Codex:  {talk_client} --socket {talk_sock} join

Terminal Talk (owner public baseline):
  Status:        {table_talk} --socket {human_sock} status
  Say:           {table_talk} --socket {human_sock} say -- \"Your message\"
  Wait reply:    {table_talk} --socket {human_sock} wait-reply <EXCHANGE_ID>
  Retry:         {table_talk} --socket {human_sock} retry <EXCHANGE_ID>
  Dismiss:       {table_talk} --socket {human_sock} dismiss <EXCHANGE_ID>
  Transcript:    {table_talk} --socket {human_sock} transcript

Documented Return (reopen after restart):
  {reopen}
==========================================",
        provider = binding.provider,
        save = ctx.save_path.display(),
        companion = config.companion_path.display(),
        series = ctx.series,
        human_abbr = ctx.human_seat.abbreviation(),
        opp_abbr = binding.club.abbreviation(),
        manager_name = binding.name,
        choice_codex = ctx.folders.choice_codex().display(),
        codex_cmd = CODEX_LAUNCH_CMD,
        choice_client = ctx.folders.choice_client().display(),
        choice_sock = config.choice_socket.display(),
        opp_flag = opp_flag,
        talk_codex = ctx.folders.talk_codex().display(),
        talk_client = ctx.folders.talk_client().display(),
        talk_sock = config.talk_socket.display(),
        table_talk = ctx.table_talk_bin.display(),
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
    let custom_assets = opts.assets.clone();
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
    let active_seat = opts
        .agent
        .or(opts.desktop_seat)
        .unwrap_or(Seat::SanFrancisco);
    let game = if let Some(original) = opts.recover_from.as_deref() {
        recover_game_with_companion(
            opts.launch,
            requested_review,
            original,
            &save,
            active_seat,
            opts.opponent.is_some(),
        )?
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

    let manager_launch = if let Some(provider) = opts.opponent {
        let folders = match installed_folders {
            Some(folders) => folders,
            None => match opts.manager_dir.as_deref() {
                Some(dir) => ManagerFolders::at(dir),
                None => ManagerFolders::default_root()?,
            },
        };
        let series = game.observe(active_seat).series;
        let dest_companion = companion_path(&save);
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
            provider: provider.as_str().to_owned(),
        };
        let config = tabletop::ManagerConfig {
            choice_socket: socket_dir.join("choice.sock"),
            talk_socket: socket_dir.join("talk.sock"),
            human_talk_socket: socket_dir.join("human-talk.sock"),
            companion_path: dest_companion,
            binding,
        };
        let table_talk_bin =
            sibling_binary(TABLE_TALK_CLIENT).unwrap_or_else(|_| PathBuf::from(TABLE_TALK_CLIENT));
        let banner_ctx = BannerContext {
            save_path: save,
            series,
            human_seat: active_seat,
            folders,
            table_talk_bin,
            custom_assets,
            custom_socket_dir: opts.socket_dir,
            custom_manager_dir: opts.manager_dir,
        };
        Some(tabletop::ManagerLaunch {
            config,
            format_banner: Box::new(move |effective_config| {
                format_startup_banner(&banner_ctx, effective_config)
            }),
        })
    } else {
        None
    };

    if let Some(seat) = opts.agent {
        tabletop::serve(game, seat, art)
    } else {
        tabletop::run(game, active_seat, art, manager_launch)
    }
}

fn recover_game_with_companion(
    launch: Launch,
    requested_review: Option<GloveReview>,
    original: &Path,
    save: &Path,
    active_seat: Seat,
    with_companion: bool,
) -> Result<Game, String> {
    if with_companion {
        CompanionStore::preflight_recover(&companion_path(original), &companion_path(save))?;
    }
    let recovered = match launch {
        Launch::GameOne => Game::recover_game_one(original, save),
        Launch::Market(page) => Game::recover_market_review(original, save, page),
        Launch::BuyRound | Launch::Glove(_) => Game::recover(original, save, requested_review),
    };
    let game = recovered.map_err(|error| {
        format!(
            "Could not recover the previous committed record for {}. {error}",
            original.display()
        )
    })?;
    if with_companion {
        let series = game.observe(active_seat).series;
        if let Err(error) = recover_companion_if_present(original, save, &series, game.revision()) {
            let _ = std::fs::remove_file(save);
            let _ = std::fs::remove_file(unfolded_record_replacement::lock_path(save));
            return Err(error);
        }
    }
    Ok(game)
}

fn recover_companion_if_present(
    original_save: &Path,
    dest_save: &Path,
    expected_series: &str,
    max_baseball_revision: u64,
) -> Result<(), String> {
    let orig_companion = companion_path(original_save);
    let orig_previous = unfolded_record_replacement::previous_path(&orig_companion);
    if std::fs::symlink_metadata(&orig_companion).is_err()
        && std::fs::symlink_metadata(&orig_previous).is_err()
    {
        return Ok(());
    }
    let dest_companion = companion_path(dest_save);
    CompanionStore::recover(
        &orig_companion,
        &dest_companion,
        expected_series,
        max_baseball_revision,
    )?;
    Ok(())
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
        assert_eq!(codex.opponent, Some(OpponentProvider::Codex));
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

        // --agent-seat cannot be combined with --opponent.
        let agent_and_opp = parse(&["--agent-seat", "sf", "--opponent", "codex"]).unwrap_err();
        assert!(agent_and_opp.contains("--agent-seat"));

        // --manager-dir requires --opponent codex or --install-manager-folders.
        let bare_manager_dir = parse(&["--manager-dir", "/tmp/mgr"]).unwrap_err();
        assert!(bare_manager_dir.contains("--manager-dir"));

        // --opponent only applies to Game One.
        assert!(parse(&["--review-buy-round", "--opponent", "codex"]).is_err());
        assert!(parse(&["--opponent", "codex", "--manager-name", "   "]).is_err());
    }

    #[test]
    fn startup_banner_names_both_guided_joins_terminal_talk_and_reopen_command() {
        let folders = ManagerFolders::at("/tmp/mgr-test");
        let save = PathBuf::from("/tmp/series-1.json");
        let config = tabletop::ManagerConfig {
            choice_socket: PathBuf::from("/tmp/socks/choice.sock"),
            talk_socket: PathBuf::from("/tmp/socks/talk.sock"),
            human_talk_socket: PathBuf::from("/tmp/socks/human-talk.sock"),
            companion_path: companion_path(&save),
            binding: ManagerBinding {
                club: Seat::NewYork,
                name: "Casey Stengel".into(),
                provider: "codex".into(),
            },
        };
        let ctx = BannerContext {
            save_path: save,
            series: "0123456789abcdef0123456789abcdef".into(),
            human_seat: Seat::SanFrancisco,
            folders,
            table_talk_bin: PathBuf::from("/tmp/bin/baseball-table-talk"),
            custom_assets: Some(PathBuf::from("/tmp/custom-assets")),
            custom_socket_dir: Some(PathBuf::from("/tmp/socks")),
            custom_manager_dir: Some(PathBuf::from("/tmp/mgr-test")),
        };
        let banner = format_startup_banner(&ctx, &config);
        assert!(banner.contains(
            "1. In bash:           cd \"/tmp/mgr-test/choice/codex\" && codex -m gpt-6.2-sol"
        ));
        assert!(banner.contains(
            "2. Paste into Codex:  /tmp/mgr-test/choice/bin/baseball-manager-choice --socket /tmp/socks/choice.sock join ny"
        ));
        assert!(banner.contains(
            "1. In bash:           cd \"/tmp/mgr-test/talk/codex\" && codex -m gpt-6.2-sol"
        ));
        assert!(banner.contains(
            "2. Paste into Codex:  /tmp/mgr-test/talk/bin/baseball-manager-talk --socket /tmp/socks/talk.sock join"
        ));
        assert!(
            banner.contains(
                "/tmp/bin/baseball-table-talk --socket /tmp/socks/human-talk.sock status"
            )
        );
        assert!(banner.contains(
            "/tmp/bin/baseball-table-talk --socket /tmp/socks/human-talk.sock retry <EXCHANGE_ID>"
        ));
        assert!(banner.contains(
            "/tmp/bin/baseball-table-talk --socket /tmp/socks/human-talk.sock dismiss <EXCHANGE_ID>"
        ));
        assert!(banner.contains(
            "--assets /tmp/custom-assets --save /tmp/series-1.json --seat sf --opponent codex --socket-dir /tmp/socks --manager-dir /tmp/mgr-test"
        ));
    }

    #[test]
    fn startup_banner_uses_restored_binding_after_companion_store_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("reopen-series.json");
        let game = Game::open_game_one(&save, Some(61)).unwrap();
        let series = game.observe(Seat::SanFrancisco).series;
        let comp = companion_path(&save);

        // First session binds a custom manager name into <save>.manager.json.
        let initial_binding = ManagerBinding {
            club: Seat::NewYork,
            name: "Billy Martin".into(),
            provider: "codex".into(),
        };
        let _store = baseball_highlights_unfolded::manager::CompanionStore::open(
            &comp,
            &series,
            initial_binding,
        )
        .unwrap();

        // Reopen without --manager-name (launch config defaults to Casey Stengel).
        let config = tabletop::ManagerConfig {
            choice_socket: dir.path().join("choice.sock"),
            talk_socket: dir.path().join("talk.sock"),
            human_talk_socket: dir.path().join("human-talk.sock"),
            companion_path: comp,
            binding: ManagerBinding {
                club: Seat::NewYork,
                name: DEFAULT_MANAGER_NAME.into(),
                provider: "codex".into(),
            },
        };
        let ctx = BannerContext {
            save_path: save,
            series,
            human_seat: Seat::SanFrancisco,
            folders: ManagerFolders::at(dir.path().join("mgr")),
            table_talk_bin: PathBuf::from("/tmp/bin/baseball-table-talk"),
            custom_assets: None,
            custom_socket_dir: None,
            custom_manager_dir: None,
        };
        let launch = tabletop::ManagerLaunch {
            config,
            format_banner: Box::new(move |effective| format_startup_banner(&ctx, effective)),
        };
        let banner =
            tabletop::open_manager_banner_for_test(&game, Seat::SanFrancisco, launch).unwrap();
        assert!(
            banner.contains("NY (Billy Martin, provider: codex)"),
            "expected restored Billy Martin in banner, got:\n{banner}"
        );
        assert!(
            banner.contains("--manager-name \"Billy Martin\""),
            "expected restored --manager-name in reopen command, got:\n{banner}"
        );
        assert!(
            !banner.contains(DEFAULT_MANAGER_NAME),
            "banner must not fall back to default name after restoring Billy Martin:\n{banner}"
        );
    }

    #[test]
    fn cli_accepts_recover_from_with_opponent_codex_and_recovers_companion() {
        let opts = parse(&[
            "--recover-from",
            "/tmp/original.json",
            "--save",
            "/tmp/fresh.json",
            "--seat",
            "sf",
            "--opponent",
            "codex",
        ])
        .unwrap();
        assert_eq!(
            opts.recover_from.as_deref(),
            Some(Path::new("/tmp/original.json"))
        );
        assert_eq!(opts.save.as_deref(), Some(Path::new("/tmp/fresh.json")));
        assert_eq!(opts.opponent, Some(OpponentProvider::Codex));

        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("orig.json");
        let fresh = dir.path().join("fresh.json");
        let mut game = Game::open_game_one(&original, Some(53)).unwrap();
        let series = game.observe(Seat::SanFrancisco).series;
        let orig_comp = companion_path(&original);
        let binding = ManagerBinding {
            club: Seat::NewYork,
            name: "Billy Martin".into(),
            provider: "codex".into(),
        };
        let _store = CompanionStore::open(&orig_comp, &series, binding.clone()).unwrap();
        let orig_comp_bytes = std::fs::read(&orig_comp).unwrap();
        let sf_obs = game.observe(Seat::SanFrancisco);
        game.submit(sf_obs.submission(baseball_highlights_unfolded::Action::KeepSix))
            .unwrap();
        let recovered = Game::recover_game_one(&original, &fresh).unwrap();
        recover_companion_if_present(&original, &fresh, &series, recovered.revision()).unwrap();
        let fresh_store =
            CompanionStore::open(companion_path(&fresh), &series, binding.clone()).unwrap();
        assert_eq!(fresh_store.record().manager, binding);
        assert_eq!(std::fs::read(&orig_comp).unwrap(), orig_comp_bytes);
    }

    #[test]
    fn recover_game_with_companion_leaves_no_partial_baseball_save_on_companion_failure() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("orig.json");
        let mut game = Game::open_game_one(&original, Some(53)).unwrap();
        let series = game.observe(Seat::SanFrancisco).series;
        let sf_obs = game.observe(Seat::SanFrancisco);
        game.submit(sf_obs.submission(baseball_highlights_unfolded::Action::KeepSix))
            .unwrap();
        drop(game);

        let orig_comp = companion_path(&original);
        let binding = ManagerBinding {
            club: Seat::NewYork,
            name: "Casey Stengel".into(),
            provider: "codex".into(),
        };

        // 1. Preflight refusal: destination companion already occupied -> no baseball save created.
        let _valid = CompanionStore::open(&orig_comp, &series, binding.clone()).unwrap();
        let dest_occupied = dir.path().join("dest-occupied.json");
        std::fs::write(companion_path(&dest_occupied), b"occupied").unwrap();
        let err = recover_game_with_companion(
            Launch::GameOne,
            None,
            &original,
            &dest_occupied,
            Seat::SanFrancisco,
            true,
        )
        .err()
        .expect("occupied dest companion must fail preflight");
        assert!(err.contains("unused --save"), "unexpected error: {err}");
        assert!(
            !dest_occupied.exists(),
            "failed preflight must not create a partial baseball save"
        );

        // 2. Preflight refusal: destination companion .previous already occupied -> no baseball save.
        let dest_prev_occupied = dir.path().join("dest-prev-occupied.json");
        std::fs::write(
            unfolded_record_replacement::previous_path(&companion_path(&dest_prev_occupied)),
            b"occupied",
        )
        .unwrap();
        let err = recover_game_with_companion(
            Launch::GameOne,
            None,
            &original,
            &dest_prev_occupied,
            Seat::SanFrancisco,
            true,
        )
        .err()
        .expect("occupied dest companion .previous must fail preflight");
        assert!(err.contains("unused --save"), "unexpected error: {err}");
        assert!(
            !dest_prev_occupied.exists(),
            "failed preflight must not create a partial baseball save"
        );

        // 3. Post-recovery failure: companion belongs to a different valid series ->
        //    cleans up the newly created baseball save so no partial save remains!
        let other_series = "ffffffffffffffffffffffffffffffff";
        assert_ne!(series, other_series);
        std::fs::remove_file(&orig_comp).unwrap();
        let _wrong = CompanionStore::open(&orig_comp, other_series, binding).unwrap();
        let dest_mismatch = dir.path().join("dest-mismatch.json");
        let err = recover_game_with_companion(
            Launch::GameOne,
            None,
            &original,
            &dest_mismatch,
            Seat::SanFrancisco,
            true,
        )
        .err()
        .expect("series mismatch must fail companion recovery");
        assert!(
            err.contains("different series"),
            "unexpected mismatch error: {err}"
        );
        assert!(
            !dest_mismatch.exists(),
            "companion failure after Game::recover must clean up the partial baseball save"
        );
        assert!(
            !companion_path(&dest_mismatch).exists(),
            "failed companion recovery must not leave a companion file behind"
        );

        // 4. Preflight refusal: corrupt companion with no .previous -> no baseball save created.
        std::fs::write(&orig_comp, b"not valid companion json").unwrap();
        let dest_corrupt = dir.path().join("dest-corrupt.json");
        assert!(
            recover_game_with_companion(
                Launch::GameOne,
                None,
                &original,
                &dest_corrupt,
                Seat::SanFrancisco,
                true,
            )
            .is_err()
        );
        assert!(
            !dest_corrupt.exists(),
            "corrupt companion preflight failure must not create a partial baseball save"
        );
    }
}
