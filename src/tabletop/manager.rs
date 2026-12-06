//! Tabletop wiring for the provisional opposing-manager three-socket probe (#265, #266).
//!
//! Hosts three strictly isolated `unfolded_tabletop::agent_transport::Transport` Unix
//! sockets on the SF–NY tabletop when opt-in `--opponent codex` is supplied:
//! - `choice.sock` -> `ChoiceHost<Reply>` (club-scoped observation + `Game::submit`)
//! - `talk.sock` -> `TalkHost<Reply>::receive` (public-only `PublicSnapshot` + companion store)
//! - `human-talk.sock` -> `TalkHost<Reply>::receive_human` (owner-only terminal conversation baseline)

use super::{Session, card_focus, controls, market_transfer, play_motion};
use baseball_highlights_unfolded::{
    Game, Refusal, Seat, Submission,
    manager::{
        ChatMessage, ChoiceHost, CompanionStore, ConversationRecord, ManagerBinding,
        PendingExchange, PublicSnapshot, Table, TalkHost,
    },
};
use bevy::prelude::*;
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Instant,
};
use unfolded_tabletop::agent_transport::{Protocol, Reply, Transport, Waker, window_waker};

#[derive(Clone)]
pub struct ManagerConfig {
    pub choice_socket: PathBuf,
    pub talk_socket: PathBuf,
    pub human_talk_socket: PathBuf,
    pub companion_path: PathBuf,
    pub binding: ManagerBinding,
}

pub struct ManagerLaunch {
    pub config: ManagerConfig,
    pub format_banner: Box<dyn FnOnce(&ManagerConfig) -> String>,
}

struct ChoiceProtocol;

impl Protocol for ChoiceProtocol {
    fn players(&self) -> &str {
        "Opposing manager choice"
    }

    fn closed(&self) -> String {
        json!({
            "status": "ended",
            "reason": "The Baseball table closed.",
        })
        .to_string()
    }
}

struct TalkProtocol;

impl Protocol for TalkProtocol {
    fn players(&self) -> &str {
        "Opposing manager talk"
    }

    fn closed(&self) -> String {
        json!({
            "status": "ended",
            "reason": "The public talk channel closed.",
        })
        .to_string()
    }
}

struct HumanTalkProtocol;

impl Protocol for HumanTalkProtocol {
    fn players(&self) -> &str {
        "Human table talk"
    }

    fn closed(&self) -> String {
        json!({
            "status": "ended",
            "reason": "The human table talk channel closed.",
        })
        .to_string()
    }
}

/// Slot populated in `Startup` once Bevy winit creates `EventLoopProxyWrapper`.
#[derive(Resource)]
pub(super) struct ManagerWakerSlot(Arc<OnceLock<Waker>>);

/// Bevy resource hosting the isolated opposing-manager transports and hosts.
#[derive(Resource)]
pub(super) struct ManagerRuntime {
    choice_transport: Option<Transport>,
    talk_transport: Option<Transport>,
    human_talk_transport: Option<Transport>,
    choice_host: ChoiceHost<Reply>,
    talk_host: TalkHost<Reply>,
}

impl ManagerRuntime {
    /// Open the sockets before `App::run()` with a deferred waker that attaches
    /// `window_waker(world)` during `Startup`, so bind/store errors fail before opening a window.
    pub(super) fn open_deferred(
        game: &Game,
        human_seat: Seat,
        config: ManagerConfig,
    ) -> Result<(Self, ManagerWakerSlot), String> {
        let slot: Arc<OnceLock<Waker>> = Arc::new(OnceLock::new());
        let slot_for_waker = Arc::clone(&slot);
        let waker: Waker = Arc::new(move || {
            if let Some(window) = slot_for_waker.get() {
                window();
            }
        });
        let runtime = Self::open(game, human_seat, config, Some(waker))?;
        Ok((runtime, ManagerWakerSlot(slot)))
    }

    pub(super) fn open(
        game: &Game,
        human_seat: Seat,
        config: ManagerConfig,
        waker: Option<Waker>,
    ) -> Result<Self, String> {
        let opponent = human_seat.opponent();
        if config.binding.club != opponent {
            return Err(format!(
                "Opposing manager club {} must oppose human club {}.",
                config.binding.club.abbreviation(),
                human_seat.abbreviation()
            ));
        }
        if config.choice_socket == config.talk_socket
            || config.choice_socket == config.human_talk_socket
            || config.talk_socket == config.human_talk_socket
        {
            return Err(
                "Choice socket, public talk socket, and human talk socket must be distinct paths."
                    .into(),
            );
        }
        for sock in [
            &config.choice_socket,
            &config.talk_socket,
            &config.human_talk_socket,
        ] {
            if let Some(parent) = sock.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(|error| {
                    format!(
                        "Could not create socket directory {}: {error}",
                        parent.display()
                    )
                })?;
            }
        }
        let series = game.observe(human_seat).series;
        let store = CompanionStore::open(&config.companion_path, &series, config.binding)?;
        let choice_transport =
            Transport::open(&config.choice_socket, ChoiceProtocol, waker.clone())
                .map_err(|error| format!("Could not open choice socket: {error}"))?;
        let talk_transport = Transport::open(&config.talk_socket, TalkProtocol, waker.clone())
            .map_err(|error| format!("Could not open public talk socket: {error}"))?;
        let human_talk_transport =
            Transport::open(&config.human_talk_socket, HumanTalkProtocol, waker)
                .map_err(|error| format!("Could not open human talk socket: {error}"))?;
        Ok(Self {
            choice_transport: Some(choice_transport),
            talk_transport: Some(talk_transport),
            human_talk_transport: Some(human_talk_transport),
            choice_host: ChoiceHost::new(opponent),
            talk_host: TalkHost::new(store),
        })
    }

    pub(super) fn binding(&self) -> &ManagerBinding {
        &self.talk_host.record().manager
    }

    pub(super) fn waiting(&self) -> bool {
        self.choice_transport
            .as_ref()
            .is_some_and(Transport::waiting)
            || self.talk_transport.as_ref().is_some_and(Transport::waiting)
            || self
                .human_talk_transport
                .as_ref()
                .is_some_and(Transport::waiting)
            || self.choice_host.has_held_choice()
    }

    pub(super) fn choice_connected(&self) -> bool {
        self.choice_host.choice_connected()
    }

    pub(super) fn talk_connected(&self) -> bool {
        self.talk_host.talk_connected()
    }

    pub(super) fn human_say(&mut self, game: &Game, text: &str) -> Result<u64, String> {
        let snapshot = PublicSnapshot::from_game(game);
        let (exchange_id, answers) = self.talk_host.human_say(&snapshot, text, Instant::now())?;
        send_answers(answers);
        Ok(exchange_id)
    }

    pub(super) fn set_muted(&mut self, game: &Game, muted: bool) -> Result<(), String> {
        let snapshot = PublicSnapshot::from_game(game);
        let answers = self.talk_host.set_muted(&snapshot, muted, Instant::now())?;
        send_answers(answers);
        Ok(())
    }

    pub(super) fn retry_exchange(&mut self, game: &Game, exchange_id: u64) -> Result<(), String> {
        let snapshot = PublicSnapshot::from_game(game);
        let answers = self
            .talk_host
            .retry_exchange(&snapshot, exchange_id, Instant::now())
            .map_err(|error| error.to_string())?;
        send_answers(answers);
        Ok(())
    }

    pub(super) fn dismiss_exchange(&mut self, game: &Game, exchange_id: u64) -> Result<(), String> {
        let snapshot = PublicSnapshot::from_game(game);
        let answers = self
            .talk_host
            .dismiss_exchange(&snapshot, exchange_id)
            .map_err(|error| error.to_string())?;
        send_answers(answers);
        Ok(())
    }

    pub(super) fn uncertain_exchanges(&self) -> Vec<&PendingExchange> {
        self.talk_host.uncertain_exchanges()
    }

    pub(super) fn record(&self) -> &ConversationRecord {
        self.talk_host.record()
    }

    pub(super) fn visible_transcript(&self) -> Vec<&ChatMessage> {
        self.talk_host.visible_transcript()
    }

    pub(super) fn close(&mut self, reason: &str) {
        send_answers(self.choice_host.close(reason));
        send_answers(self.talk_host.close(reason));
        if let Some(transport) = self.choice_transport.take() {
            transport.close();
        }
        if let Some(transport) = self.talk_transport.take() {
            transport.close();
        }
        if let Some(transport) = self.human_talk_transport.take() {
            transport.close();
        }
    }
}

impl Drop for ManagerRuntime {
    fn drop(&mut self) {
        self.close("The Baseball table closed.");
    }
}

pub(super) fn attach_window_waker(world: &mut World) {
    let Some(waker) = window_waker(world) else {
        return;
    };
    if let Some(slot) = world.get_resource::<ManagerWakerSlot>() {
        let _ = slot.0.set(waker.clone());
    }
    if world
        .get_resource::<ManagerRuntime>()
        .is_some_and(ManagerRuntime::waiting)
    {
        waker();
    }
}

struct TableAdapter<'a, 's, 'u> {
    session: &'a mut ResMut<'s, Session>,
    ui: &'a mut ResMut<'u, controls::Interface>,
    settled: bool,
}

impl Table for TableAdapter<'_, '_, '_> {
    fn game(&self) -> &Game {
        &self.session.game
    }

    fn settled(&self) -> bool {
        self.settled
    }

    fn commit(&mut self, submission: Submission) -> Result<(), Refusal> {
        self.session
            .bypass_change_detection()
            .game
            .submit(submission)?;
        self.session.set_changed();
        let view = self.session.game.observe(self.session.seat);
        self.ui.reset_for(&view);
        Ok(())
    }
}

pub(super) fn poll(
    runtime: Option<ResMut<ManagerRuntime>>,
    mut session: ResMut<Session>,
    mut ui: ResMut<controls::Interface>,
    card_focus: Res<card_focus::Interaction>,
    market_transfer: Res<market_transfer::Playback>,
    play_motion: Option<Res<play_motion::Playback>>,
) {
    let Some(mut runtime) = runtime else {
        return;
    };
    let runtime = &mut *runtime;
    let now = Instant::now();
    let settled = !card_focus.waiting()
        && !market_transfer.moving()
        && !play_motion
            .as_ref()
            .is_some_and(|playback| playback.moving());

    // 1. Choice authority step: accesses ONLY opposing seat observation + Game::submit.
    {
        let mut table = TableAdapter {
            session: &mut session,
            ui: &mut ui,
            settled,
        };
        runtime.choice_host.end_hung_up(Reply::hung_up, now);
        if let Some(transport) = &runtime.choice_transport {
            for incoming in transport.take() {
                let answers =
                    runtime
                        .choice_host
                        .receive(&mut table, incoming.reply, &incoming.line, now);
                send_answers(answers);
            }
        }
        let settled_answers = runtime.choice_host.settle(&mut table, now);
        send_answers(settled_answers);
        let polled = runtime.choice_host.poll(&table, now);
        send_answers(polled);
    }

    // 2. Public conversation authority step: strictly isolated, receives ONLY PublicSnapshot.
    {
        let snapshot = PublicSnapshot::from_game(&session.game);
        runtime.talk_host.end_hung_up(Reply::hung_up);
        if let Some(transport) = &runtime.talk_transport {
            for incoming in transport.take() {
                let answers =
                    runtime
                        .talk_host
                        .receive(&snapshot, incoming.reply, &incoming.line, now);
                send_answers(answers);
            }
        }
        if let Some(transport) = &runtime.human_talk_transport {
            for incoming in transport.take() {
                let answers =
                    runtime
                        .talk_host
                        .receive_human(&snapshot, incoming.reply, &incoming.line, now);
                send_answers(answers);
            }
        }
        let polled = runtime.talk_host.poll(&snapshot, now);
        send_answers(polled);
    }
}

fn send_answers(answers: Vec<(Reply, serde_json::Value)>) {
    for (reply, answer) in answers {
        reply.send(answer.to_string());
    }
}
