mod tabletop;

use baseball_highlights_unfolded::{
    BuyRoundFixture, Game, GloveReview, MarketPage, Seat,
    assets::Collection,
    manager::{
        CHOICE_CLIENT, CompanionStore, ManagerBinding, ManagerFolders, TALK_CLIENT, companion_path,
        provider_display_label,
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
const CLAUDE_CODE_LAUNCH_CMD: &str = "claude";

const USAGE: &str = "Usage: baseball-highlights-unfolded [--assets DIRECTORY] [--save FILE] [--recover-from ORIGINAL] [--seed N | --review-buy-round | --review-glove | --review-glove-rulebook | --review-market PAGE | --review-last-free-agent] [--seat sf|ny | --agent-seat sf|ny] [--opponent codex|claude-code [--manager-name NAME] [--socket-dir DIR]] [--manager-dir DIR] [--install-manager-folders]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Launch {
    #[default]
    GameOne,
    BuyRound,
    Glove(GloveReview),
    Market(MarketPage),
    LastFreeAgent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpponentProvider {
    Codex,
    ClaudeCode,
}

impl OpponentProvider {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "codex" => Ok(Self::Codex),
            "claude-code" => Ok(Self::ClaudeCode),
            other => Err(format!(
                "Unsupported opponent provider '{other}'; supported: codex, claude-code."
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
        }
    }
}

fn shell_quote(raw: &str) -> String {
    let safe_bare = !raw.is_empty()
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-:=@+%".contains(c));
    if safe_bare {
        raw.to_owned()
    } else {
        format!("'{}'", raw.replace('\'', "'\\''"))
    }
}

fn shell_quote_path(path: &Path) -> String {
    shell_quote(&path.display().to_string())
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
                Some("--review-last-free-agent") if matches!(opts.launch, Launch::GameOne) => {
                    opts.launch = Launch::LastFreeAgent;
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
                        .ok_or(
                            "--opponent requires a provider name (supported: codex, claude-code).",
                        )?;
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
        if self.launch == Launch::LastFreeAgent && self.save.is_none() {
            return Err("--review-last-free-agent requires --save FILE.".into());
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
            return Err("--manager-name requires --opponent codex|claude-code.".into());
        }
        if self.socket_dir.is_some() && self.opponent.is_none() {
            return Err("--socket-dir requires --opponent codex|claude-code.".into());
        }
        if self.manager_dir.is_some() && self.opponent.is_none() && !self.install_manager_folders {
            return Err(
                "--manager-dir requires --opponent codex|claude-code or --install-manager-folders."
                    .into(),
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

fn launcher_binary() -> PathBuf {
    env::current_exe().unwrap_or_else(|_| PathBuf::from("baseball-highlights-unfolded"))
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

fn resolve_manager_folders(manager_dir: Option<&Path>) -> Result<ManagerFolders, String> {
    match manager_dir {
        Some(dir) => Ok(ManagerFolders::at(dir)),
        None => ManagerFolders::default_root(),
    }
}

fn install_into_folders(folders: &ManagerFolders) -> Result<(), String> {
    let built_choice = sibling_binary(CHOICE_CLIENT)?;
    let built_talk = sibling_binary(TALK_CLIENT)?;
    folders.install(&built_choice, &built_talk)
}

fn preflight_claude_save_paths(
    folders: &ManagerFolders,
    save: &Path,
    recover_from: Option<&Path>,
) -> Result<(), String> {
    let _ = folders.save_deny_rules(save)?;
    if let Some(original) = recover_from {
        let _ = folders.save_deny_rules(original)?;
    }
    Ok(())
}

fn scope_claude_save_paths(
    folders: &ManagerFolders,
    save: &Path,
    recover_from: Option<&Path>,
) -> Result<(), String> {
    folders.scope_save_path(save)?;
    if let Some(original) = recover_from {
        folders.scope_save_path(original)?;
    }
    Ok(())
}

struct BannerContext {
    save_path: PathBuf,
    series: String,
    human_seat: Seat,
    folders: ManagerFolders,
    launcher_bin: PathBuf,
    table_talk_bin: PathBuf,
    custom_assets: Option<PathBuf>,
    custom_socket_dir: Option<PathBuf>,
    custom_manager_dir: Option<PathBuf>,
}

struct ReopenArgs<'a> {
    executable: &'a Path,
    custom_assets: Option<&'a Path>,
    recover_from: Option<&'a Path>,
    save_path: &'a Path,
    human_seat: Seat,
    provider: &'a str,
    manager_name: &'a str,
    custom_socket_dir: Option<&'a Path>,
    custom_manager_dir: Option<&'a Path>,
}

fn format_reopen_command(args: &ReopenArgs<'_>) -> String {
    let mut cmd = shell_quote_path(args.executable);
    if let Some(assets) = args.custom_assets {
        cmd.push_str(&format!(" --assets {}", shell_quote_path(assets)));
    }
    if let Some(original) = args.recover_from {
        cmd.push_str(&format!(" --recover-from {}", shell_quote_path(original)));
    }
    cmd.push_str(&format!(
        " --save {} --seat {} --opponent {}",
        shell_quote_path(args.save_path),
        seat_flag(args.human_seat),
        shell_quote(args.provider),
    ));
    if args.manager_name != DEFAULT_MANAGER_NAME {
        cmd.push_str(&format!(
            " --manager-name {}",
            shell_quote(args.manager_name)
        ));
    }
    if let Some(dir) = args.custom_socket_dir {
        cmd.push_str(&format!(" --socket-dir {}", shell_quote_path(dir)));
    }
    if let Some(dir) = args.custom_manager_dir {
        cmd.push_str(&format!(" --manager-dir {}", shell_quote_path(dir)));
    }
    cmd
}

fn check_provider_conflict(
    opts: &CliOptions,
    save: &Path,
    requested: OpponentProvider,
    launcher_bin: &Path,
) -> Result<(), String> {
    let existing = match opts.recover_from.as_deref() {
        Some(original) => CompanionStore::inspect_recoverable(&companion_path(original))
            .ok()
            .flatten(),
        None => CompanionStore::inspect(companion_path(save)).ok().flatten(),
    };
    let Some(record) = existing else {
        return Ok(());
    };
    if record.manager.provider == requested.as_str() {
        return Ok(());
    }
    let stored_provider = record.manager.provider.as_str();
    let stored_label = provider_display_label(stored_provider);
    let requested_label = provider_display_label(requested.as_str());
    let corrected = format_reopen_command(&ReopenArgs {
        executable: launcher_bin,
        custom_assets: opts.assets.as_deref(),
        recover_from: opts.recover_from.as_deref(),
        save_path: save,
        human_seat: record.manager.club.opponent(),
        provider: stored_provider,
        manager_name: &record.manager.name,
        custom_socket_dir: opts.socket_dir.as_deref(),
        custom_manager_dir: opts.manager_dir.as_deref(),
    });
    let action = if opts.recover_from.is_some() {
        "Recover"
    } else {
        "Reopen"
    };
    Err(format!(
        "Cannot open this series with --opponent {req} ({req_label}): it is already managed by {name} ({club}, {stored_label}, provider: {stored}).\n\
         No game or companion files were modified.\n\
         {action} with:\n  {corrected}",
        req = requested.as_str(),
        req_label = requested_label,
        name = record.manager.name,
        club = record.manager.club.abbreviation(),
        stored_label = stored_label,
        stored = stored_provider,
        action = action,
        corrected = corrected,
    ))
}

fn format_startup_banner(ctx: &BannerContext, config: &tabletop::ManagerConfig) -> String {
    let binding = &config.binding;
    let opp_flag = seat_flag(binding.club);
    let (choice_folder, talk_folder, launch_cmd) = match binding.provider.as_str() {
        "claude-code" => (
            ctx.folders.choice_claude_code(),
            ctx.folders.talk_claude_code(),
            CLAUDE_CODE_LAUNCH_CMD,
        ),
        _ => (
            ctx.folders.choice_codex(),
            ctx.folders.talk_codex(),
            CODEX_LAUNCH_CMD,
        ),
    };
    let tool_label = provider_display_label(&binding.provider);
    let paste_label = format!("Paste into {tool_label}:");
    let reopen = format_reopen_command(&ReopenArgs {
        executable: &ctx.launcher_bin,
        custom_assets: ctx.custom_assets.as_deref(),
        recover_from: None,
        save_path: &ctx.save_path,
        human_seat: ctx.human_seat,
        provider: &binding.provider,
        manager_name: &binding.name,
        custom_socket_dir: ctx.custom_socket_dir.as_deref(),
        custom_manager_dir: ctx.custom_manager_dir.as_deref(),
    });

    format!(
        "\
=== Opposing Manager Ready ({tool_label}) ===
Save:            {save}
Companion:       {companion}
Series:          {series}
Human club:      {human_abbr}
Opponent club:   {opp_abbr} ({manager_name}, provider: {provider})

Guided Join 1 (Choice role - Terminal 1):
  1. {bash_label:<25}cd -- {choice_dir} && {launch_cmd}
  2. {paste_label:<25}{choice_client} --socket {choice_sock} join {opp_flag}

Guided Join 2 (Public Talk role - Terminal 2):
  1. {bash_label:<25}cd -- {talk_dir} && {launch_cmd}
  2. {paste_label:<25}{talk_client} --socket {talk_sock} join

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
        tool_label = tool_label,
        provider = binding.provider,
        save = ctx.save_path.display(),
        companion = config.companion_path.display(),
        series = ctx.series,
        human_abbr = ctx.human_seat.abbreviation(),
        opp_abbr = binding.club.abbreviation(),
        manager_name = binding.name,
        bash_label = "In bash:",
        paste_label = paste_label,
        choice_dir = shell_quote_path(&choice_folder),
        launch_cmd = launch_cmd,
        choice_client = shell_quote_path(&ctx.folders.choice_client()),
        choice_sock = shell_quote_path(&config.choice_socket),
        opp_flag = opp_flag,
        talk_dir = shell_quote_path(&talk_folder),
        talk_client = shell_quote_path(&ctx.folders.talk_client()),
        talk_sock = shell_quote_path(&config.talk_socket),
        table_talk = shell_quote_path(&ctx.table_talk_bin),
        human_sock = shell_quote_path(&config.human_talk_socket),
        reopen = reopen,
    )
}

fn format_install_summary(folders: &ManagerFolders) -> String {
    format!(
        "\
Installed opposing-manager folders under {root}:
  Choice Claude Code folder: {choice_claude}
  Choice Codex folder:       {choice_codex}
  Choice client:             {choice_client}
  Talk Claude Code folder:   {talk_claude}
  Talk Codex folder:         {talk_codex}
  Talk client:               {talk_client}",
        root = folders.root().display(),
        choice_claude = folders.choice_claude_code().display(),
        choice_codex = folders.choice_codex().display(),
        choice_client = folders.choice_client().display(),
        talk_claude = folders.talk_claude_code().display(),
        talk_codex = folders.talk_codex().display(),
        talk_client = folders.talk_client().display(),
    )
}

fn run() -> Result<(), String> {
    let opts = CliOptions::parse(env::args_os().skip(1))?;
    if opts.help {
        println!("{USAGE}\nRecover ORIGINAL.previous into an unused --save FILE.");
        return Ok(());
    }
    if opts.is_install_only() {
        let folders = resolve_manager_folders(opts.manager_dir.as_deref())?;
        install_into_folders(&folders)?;
        println!("{}", format_install_summary(&folders));
        return Ok(());
    }

    let home = || {
        env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("Set HOME or supply --assets and --save.")
    };
    let staged = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("local/issue-43/assets");
    let custom_assets = opts.assets.clone();
    let assets = match opts.assets.clone() {
        Some(path) => path,
        None if matches!(opts.launch, Launch::GameOne) && staged.is_dir() => staged,
        None => home()?.join("Pictures/Baseball Highlights: 2045 Recovered"),
    };
    let save = match opts.save.clone() {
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
                Launch::Market(_) | Launch::LastFreeAgent => {
                    unreachable!("market reviews require an explicit save")
                }
            };
            state.join("baseball-highlights-unfolded").join(filename)
        }
    };

    let launcher_bin = launcher_binary();
    let manager_folders = if let Some(provider) = opts.opponent {
        check_provider_conflict(&opts, &save, provider, &launcher_bin)?;
        let folders = resolve_manager_folders(opts.manager_dir.as_deref())?;
        if provider == OpponentProvider::ClaudeCode {
            preflight_claude_save_paths(&folders, &save, opts.recover_from.as_deref())?;
        }
        Some(folders)
    } else if opts.install_manager_folders {
        Some(resolve_manager_folders(opts.manager_dir.as_deref())?)
    } else {
        None
    };

    if opts.install_manager_folders
        && let Some(folders) = manager_folders.as_ref()
    {
        install_into_folders(folders)?;
    }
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
            Launch::LastFreeAgent => {
                Game::open_buy_round_fixture(&save, BuyRoundFixture::LastFreeAgent)
            }
            Launch::BuyRound => Game::open(&save),
        }
        .map_err(|error| {
            format!("{error} To start a fresh series, use --save FILE with an unused path.")
        })?
    };

    let manager_launch = if let Some(provider) = opts.opponent {
        let folders = manager_folders.expect("manager folders resolved when --opponent is set");
        if provider == OpponentProvider::ClaudeCode {
            scope_claude_save_paths(&folders, &save, opts.recover_from.as_deref())?;
        }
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
            launcher_bin,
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
        Launch::LastFreeAgent => {
            Game::recover_buy_round_fixture(original, save, BuyRoundFixture::LastFreeAgent)
        }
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

    static EXEC_SCRIPT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn parse(args: &[&str]) -> Result<CliOptions, String> {
        CliOptions::parse(args.iter().map(OsString::from))
    }

    fn make_arg_echo_script(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(
            path,
            b"#!/bin/sh\nfor a in \"$@\"; do printf '%s\\0' \"$a\"; done\n",
        )
        .unwrap();
        let mut perms = std::fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).unwrap();
    }

    fn run_verbatim_command_from_tmp(cmd_line: &str) -> Vec<OsString> {
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", cmd_line])
            .current_dir("/tmp")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "verbatim command failed (status={:?}) stderr={:?}: {cmd_line}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr),
        );
        out.stdout
            .split(|&b| b == 0)
            .filter(|chunk| !chunk.is_empty())
            .map(|chunk| OsString::from(String::from_utf8(chunk.to_vec()).unwrap()))
            .collect()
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
    fn last_free_agent_review_needs_its_own_save_and_excludes_other_reviews() {
        let review = parse(&["--review-last-free-agent", "--save", "/tmp/last.json"]).unwrap();
        assert_eq!(review.launch, Launch::LastFreeAgent);
        let missing_save = parse(&["--review-last-free-agent"]).unwrap_err();
        assert!(missing_save.contains("--save FILE"));
        assert!(parse(&["--review-market", "2", "--review-last-free-agent"]).is_err());
        assert!(parse(&["--review-last-free-agent", "--opponent", "codex"]).is_err());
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
            launcher_bin: PathBuf::from("/tmp/bin/baseball-highlights-unfolded"),
            table_talk_bin: PathBuf::from("/tmp/bin/baseball-table-talk"),
            custom_assets: Some(PathBuf::from("/tmp/custom-assets")),
            custom_socket_dir: Some(PathBuf::from("/tmp/socks")),
            custom_manager_dir: Some(PathBuf::from("/tmp/mgr-test")),
        };
        let banner = format_startup_banner(&ctx, &config);
        assert!(banner.contains("cd -- /tmp/mgr-test/choice/codex && codex -m gpt-6.2-sol"));
        assert!(banner.contains(
            "/tmp/mgr-test/choice/bin/baseball-manager-choice --socket /tmp/socks/choice.sock join ny"
        ));
        assert!(banner.contains("cd -- /tmp/mgr-test/talk/codex && codex -m gpt-6.2-sol"));
        assert!(banner.contains(
            "/tmp/mgr-test/talk/bin/baseball-manager-talk --socket /tmp/socks/talk.sock join"
        ));
        assert!(banner.contains("Paste into Codex:"));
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
            "/tmp/bin/baseball-highlights-unfolded --assets /tmp/custom-assets --save /tmp/series-1.json --seat sf --opponent codex --socket-dir /tmp/socks --manager-dir /tmp/mgr-test"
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
            launcher_bin: PathBuf::from("/tmp/bin/baseball-highlights-unfolded"),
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
            banner.contains("--manager-name 'Billy Martin'"),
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

    #[test]
    fn cli_accepts_claude_code_opponent_and_banner_quotes_spaced_paths() {
        let claude = parse(&[
            "--assets",
            "/tmp/Baseball Highlights: 2045 Recovered",
            "--save",
            "/tmp/my saves/game 1.json",
            "--seat",
            "ny",
            "--opponent",
            "claude-code",
            "--manager-name",
            "Casey 'Ol' Stengel",
            "--socket-dir",
            "/tmp/my socks",
            "--manager-dir",
            "/tmp/mgr-test",
        ])
        .unwrap();
        assert_eq!(claude.opponent, Some(OpponentProvider::ClaudeCode));
        assert_eq!(claude.desktop_seat, Some(Seat::NewYork));

        let bad_provider = parse(&["--opponent", "unknown-bot"]).unwrap_err();
        assert!(bad_provider.contains("codex") && bad_provider.contains("claude-code"));

        let folders = ManagerFolders::at("/tmp/mgr-test");
        let install_summary = format_install_summary(&folders);
        assert!(
            install_summary.contains("Choice Claude Code folder: /tmp/mgr-test/choice/claude-code")
        );
        assert!(install_summary.contains("Choice Codex folder:       /tmp/mgr-test/choice/codex"));
        assert!(
            install_summary.contains("Talk Claude Code folder:   /tmp/mgr-test/talk/claude-code")
        );
        assert!(install_summary.contains("Talk Codex folder:         /tmp/mgr-test/talk/codex"));

        let _exec_guard = EXEC_SCRIPT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stub_dir = tempfile::tempdir().unwrap();
        let spaced_launcher = stub_dir
            .path()
            .join("my bin dir/baseball-highlights-unfolded");
        make_arg_echo_script(&spaced_launcher);

        let save = PathBuf::from("/tmp/my saves/game 1.json");
        let config = tabletop::ManagerConfig {
            choice_socket: PathBuf::from("/tmp/my socks/choice.sock"),
            talk_socket: PathBuf::from("/tmp/my socks/talk.sock"),
            human_talk_socket: PathBuf::from("/tmp/my socks/human-talk.sock"),
            companion_path: companion_path(&save),
            binding: ManagerBinding {
                club: Seat::SanFrancisco,
                name: "Casey 'Ol' Stengel".into(),
                provider: "claude-code".into(),
            },
        };
        let ctx = BannerContext {
            save_path: save.clone(),
            series: "0123456789abcdef0123456789abcdef".into(),
            human_seat: Seat::NewYork,
            folders,
            launcher_bin: spaced_launcher.clone(),
            table_talk_bin: PathBuf::from("/tmp/my bin/baseball-table-talk"),
            custom_assets: Some(PathBuf::from("/tmp/Baseball Highlights: 2045 Recovered")),
            custom_socket_dir: Some(PathBuf::from("/tmp/my socks")),
            custom_manager_dir: Some(PathBuf::from("/tmp/mgr-test")),
        };
        let banner = format_startup_banner(&ctx, &config);
        assert_eq!(banner.matches("Guided Join ").count(), 2);
        assert!(banner.contains("Opponent club:   SF (Casey 'Ol' Stengel, provider: claude-code)"));
        assert!(banner.contains("cd -- /tmp/mgr-test/choice/claude-code && claude"));
        assert!(banner.contains("cd -- /tmp/mgr-test/talk/claude-code && claude"));
        assert!(banner.contains("Paste into Claude Code:"));
        assert!(banner.contains(
            "/tmp/mgr-test/choice/bin/baseball-manager-choice --socket '/tmp/my socks/choice.sock' join sf"
        ));
        assert!(banner.contains(
            "/tmp/mgr-test/talk/bin/baseball-manager-talk --socket '/tmp/my socks/talk.sock' join"
        ));
        assert!(banner.contains(
            "'/tmp/my bin/baseball-table-talk' --socket '/tmp/my socks/human-talk.sock' status"
        ));
        let expected_quoted_exe = format!("'{}'", spaced_launcher.display());
        let expected_return_line = format!(
            "{expected_quoted_exe} --assets '/tmp/Baseball Highlights: 2045 Recovered' --save '/tmp/my saves/game 1.json' --seat ny --opponent claude-code --manager-name 'Casey '\\''Ol'\\'' Stengel' --socket-dir '/tmp/my socks' --manager-dir /tmp/mgr-test"
        );
        let return_line = banner
            .lines()
            .skip_while(|line| !line.starts_with("Documented Return"))
            .nth(1)
            .map(str::trim)
            .expect("missing Documented Return line in banner");
        assert_eq!(return_line, expected_return_line);
        // Execute the EXACT verbatim printed Documented Return command via /bin/sh -c
        // from /tmp with minimal PATH (no shifting off the program name!).
        let parsed_return = CliOptions::parse(run_verbatim_command_from_tmp(return_line)).unwrap();
        assert_eq!(parsed_return.opponent, Some(OpponentProvider::ClaudeCode));
        assert_eq!(parsed_return.desktop_seat, Some(Seat::NewYork));
        assert_eq!(parsed_return.save.as_deref(), Some(save.as_path()));
        assert_eq!(
            parsed_return.manager_name.as_deref(),
            Some("Casey 'Ol' Stengel")
        );
        assert_eq!(
            parsed_return.assets.as_deref(),
            Some(Path::new("/tmp/Baseball Highlights: 2045 Recovered"))
        );
        assert_eq!(
            parsed_return.socket_dir.as_deref(),
            Some(Path::new("/tmp/my socks"))
        );
        assert_eq!(
            parsed_return.manager_dir.as_deref(),
            Some(Path::new("/tmp/mgr-test"))
        );
    }

    #[test]
    fn provider_conflict_preserves_all_files_and_prints_working_reopen_command_both_ways() {
        for (stored_provider, wrong_provider, stored_label) in [
            (
                OpponentProvider::ClaudeCode,
                OpponentProvider::Codex,
                "Claude Code",
            ),
            (
                OpponentProvider::Codex,
                OpponentProvider::ClaudeCode,
                "Codex",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let save_dir = dir.path().join("my series dir");
            std::fs::create_dir_all(&save_dir).unwrap();
            let save = save_dir.join("game 1.json");
            let mut game = Game::open_game_one(&save, Some(61)).unwrap();
            let series = game.observe(Seat::SanFrancisco).series;
            // Make one commit so <save>.previous exists too.
            let sf_obs = game.observe(Seat::SanFrancisco);
            game.submit(sf_obs.submission(baseball_highlights_unfolded::Action::KeepSix))
                .unwrap();
            drop(game);

            let comp = companion_path(&save);
            let stored_binding = ManagerBinding {
                club: Seat::NewYork,
                name: "Billy Martin".into(),
                provider: stored_provider.as_str().into(),
            };
            let store = CompanionStore::open(&comp, &series, stored_binding.clone()).unwrap();
            let mut talk: baseball_highlights_unfolded::manager::TalkHost<usize> =
                baseball_highlights_unfolded::manager::TalkHost::new(store);
            let reopened_game = Game::open_game_one(&save, None).unwrap();
            let snap =
                baseball_highlights_unfolded::manager::PublicSnapshot::from_game(&reopened_game);
            let _ = talk
                .human_say(&snap, "Play ball!", std::time::Instant::now())
                .unwrap();
            drop(talk);
            drop(reopened_game);

            let save_prev = unfolded_record_replacement::previous_path(&save);
            let comp_prev = unfolded_record_replacement::previous_path(&comp);
            let snap_save = std::fs::read(&save).unwrap();
            let snap_save_prev = std::fs::read(&save_prev).unwrap();
            let snap_comp = std::fs::read(&comp).unwrap();
            let snap_comp_prev = std::fs::read(&comp_prev).unwrap();

            let _exec_guard = EXEC_SCRIPT_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let launcher_bin = dir.path().join("my bin dir/baseball-highlights-unfolded");
            make_arg_echo_script(&launcher_bin);

            // 1. Conflicting direct reopen stops cleanly and prints a verbatim-executable command.
            let wrong_opts = CliOptions::parse(
                [
                    "--assets",
                    "/tmp/Baseball Highlights: 2045 Recovered",
                    "--save",
                    save.to_str().unwrap(),
                    "--seat",
                    "sf",
                    "--opponent",
                    wrong_provider.as_str(),
                    "--socket-dir",
                    "/tmp/my socks",
                ]
                .into_iter()
                .map(OsString::from),
            )
            .unwrap();
            let err = check_provider_conflict(&wrong_opts, &save, wrong_provider, &launcher_bin)
                .expect_err("conflicting provider must fail preflight");
            assert!(err.contains(stored_provider.as_str()), "{err}");
            assert!(err.contains(stored_label), "{err}");
            assert!(err.contains("Billy Martin"), "{err}");
            assert!(err.contains("NY"), "{err}");

            // All four files remain byte-for-byte untouched.
            assert_eq!(std::fs::read(&save).unwrap(), snap_save);
            assert_eq!(std::fs::read(&save_prev).unwrap(), snap_save_prev);
            assert_eq!(std::fs::read(&comp).unwrap(), snap_comp);
            assert_eq!(std::fs::read(&comp_prev).unwrap(), snap_comp_prev);

            // Extract the printed command line and execute it VERBATIM via /bin/sh -c
            // from /tmp with minimal PATH (no shifting off the program name!).
            let cmd_line = err
                .lines()
                .skip_while(|line| line.trim() != "Reopen with:")
                .nth(1)
                .map(str::trim)
                .unwrap_or_else(|| panic!("missing Reopen with command in:\n{err}"));
            let parsed_args = run_verbatim_command_from_tmp(cmd_line);
            let corrected_opts = CliOptions::parse(parsed_args).unwrap();
            assert_eq!(corrected_opts.opponent, Some(stored_provider));
            assert_eq!(corrected_opts.save.as_deref(), Some(save.as_path()));
            assert_eq!(corrected_opts.desktop_seat, Some(Seat::SanFrancisco));
            assert_eq!(corrected_opts.manager_name.as_deref(), Some("Billy Martin"));
            assert_eq!(
                corrected_opts.assets.as_deref(),
                Some(Path::new("/tmp/Baseball Highlights: 2045 Recovered"))
            );
            assert_eq!(
                corrected_opts.socket_dir.as_deref(),
                Some(Path::new("/tmp/my socks"))
            );
            check_provider_conflict(&corrected_opts, &save, stored_provider, &launcher_bin)
                .unwrap();

            // 2. Conflicting --recover-from also stops before touching original or creating dest
            //    and prints a verbatim-executable Recover command!
            let dest = save_dir.join("recovered game.json");
            let wrong_recover = CliOptions::parse(
                [
                    "--recover-from",
                    save.to_str().unwrap(),
                    "--save",
                    dest.to_str().unwrap(),
                    "--seat",
                    "sf",
                    "--opponent",
                    wrong_provider.as_str(),
                ]
                .into_iter()
                .map(OsString::from),
            )
            .unwrap();
            let rec_err =
                check_provider_conflict(&wrong_recover, &dest, wrong_provider, &launcher_bin)
                    .expect_err("conflicting provider on --recover-from must fail preflight");
            assert!(rec_err.contains("--recover-from"), "{rec_err}");
            assert!(rec_err.contains(stored_provider.as_str()), "{rec_err}");
            assert!(!dest.exists());
            assert_eq!(std::fs::read(&save).unwrap(), snap_save);
            assert_eq!(std::fs::read(&save_prev).unwrap(), snap_save_prev);
            assert_eq!(std::fs::read(&comp).unwrap(), snap_comp);
            assert_eq!(std::fs::read(&comp_prev).unwrap(), snap_comp_prev);

            let recover_cmd_line = rec_err
                .lines()
                .skip_while(|line| line.trim() != "Recover with:")
                .nth(1)
                .map(str::trim)
                .unwrap_or_else(|| panic!("missing Recover with command in:\n{rec_err}"));
            let parsed_recover_args = run_verbatim_command_from_tmp(recover_cmd_line);
            let corrected_recover = CliOptions::parse(parsed_recover_args).unwrap();
            assert_eq!(corrected_recover.opponent, Some(stored_provider));
            assert_eq!(
                corrected_recover.recover_from.as_deref(),
                Some(save.as_path())
            );
            assert_eq!(corrected_recover.save.as_deref(), Some(dest.as_path()));
            check_provider_conflict(&corrected_recover, &dest, stored_provider, &launcher_bin)
                .unwrap();
        }
    }

    #[test]
    fn claude_code_recover_from_preflight_and_scope_protect_both_save_and_original() {
        let _exec_guard = EXEC_SCRIPT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let fake_choice = dir.path().join("built-choice");
        let fake_talk = dir.path().join("built-talk");
        std::fs::write(&fake_choice, b"#!/bin/sh\necho choice\n").unwrap();
        std::fs::write(&fake_talk, b"#!/bin/sh\necho talk\n").unwrap();

        let mgr_dir = dir.path().join("mgr");
        let folders = ManagerFolders::at(&mgr_dir);
        folders.install(&fake_choice, &fake_talk).unwrap();

        let orig_dir = dir.path().join("orig saves");
        let dest_dir = dir.path().join("dest saves");
        std::fs::create_dir_all(&orig_dir).unwrap();
        std::fs::create_dir_all(&dest_dir).unwrap();
        let orig_save = orig_dir.join("original 1.json");
        let dest_save = dest_dir.join("recovered 1.json");

        // 1. Invalid --recover-from (inside manager folder or with glob metacharacters) is
        //    refused during preflight BEFORE modifying either role's .claude/settings.json!
        let choice_settings_path = folders.choice_claude_code().join(".claude/settings.json");
        let talk_settings_path = folders.talk_claude_code().join(".claude/settings.json");
        let before_choice = std::fs::read(&choice_settings_path).unwrap();
        let before_talk = std::fs::read(&talk_settings_path).unwrap();

        for bad_orig in [
            folders.choice_claude_code().join("orig.json"),
            folders.talk_dir().join("orig.json"),
            dir.path().join("bad[1]/orig.json"),
        ] {
            let err = preflight_claude_save_paths(&folders, &dest_save, Some(&bad_orig))
                .expect_err("invalid --recover-from must fail preflight");
            assert!(
                err.contains("manager folder") || err.contains("Read(...)"),
                "unexpected error for {}: {err}",
                bad_orig.display()
            );
            assert_eq!(std::fs::read(&choice_settings_path).unwrap(), before_choice);
            assert_eq!(std::fs::read(&talk_settings_path).unwrap(), before_talk);
        }

        // 2. Valid --recover-from in a separate custom directory + --save both get Read(...) deny
        //    rules in BOTH Claude Code role folders!
        preflight_claude_save_paths(&folders, &dest_save, Some(&orig_save)).unwrap();
        scope_claude_save_paths(&folders, &dest_save, Some(&orig_save)).unwrap();

        // Also verify a /tmp-resident --recover-from adds file-level deny rules without denying /tmp.
        let tmp_orig = PathBuf::from("/tmp/recover-from-orig-series.json");
        preflight_claude_save_paths(&folders, &dest_save, Some(&tmp_orig)).unwrap();
        scope_claude_save_paths(&folders, &dest_save, Some(&tmp_orig)).unwrap();

        for role_dir in [folders.choice_claude_code(), folders.talk_claude_code()] {
            let settings: serde_json::Value = serde_json::from_slice(
                &std::fs::read(role_dir.join(".claude/settings.json")).unwrap(),
            )
            .unwrap();
            let deny: Vec<&str> = settings["permissions"]["deny"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            let expected_orig = format!("Read(/{}/**)", orig_dir.display());
            let expected_dest = format!("Read(/{}/**)", dest_dir.display());
            assert!(
                deny.contains(&expected_orig.as_str()),
                "expected --recover-from deny {expected_orig} in {}: {deny:#?}",
                role_dir.display()
            );
            assert!(
                deny.contains(&expected_dest.as_str()),
                "expected --save deny {expected_dest} in {}: {deny:#?}",
                role_dir.display()
            );
            assert!(deny.contains(&"Read(//tmp/recover-from-orig-series.json)"));
            assert!(deny.contains(&"Read(//tmp/recover-from-orig-series.json.*)"));
            assert!(!deny.contains(&"Read(//tmp/**)"));
        }
    }
}
