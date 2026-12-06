//! Tabletop wiring for the provisional opposing-manager two-socket probe (#265).
//!
//! Hosts two strictly isolated `unfolded_tabletop::agent_transport::Transport` Unix
//! sockets on the SF–NY tabletop:
//! - choice socket -> `ChoiceHost<Reply>` (club-scoped observation + `Game::submit`)
//! - talk socket -> `TalkHost<Reply>` (public-only `PublicSnapshot` + companion store)

use super::{Session, card_focus, controls, market_transfer, play_motion};
use baseball_highlights_unfolded::{
    Game, Refusal, Submission,
    manager::{ChoiceHost, PublicSnapshot, Table, TalkHost},
};
use bevy::prelude::*;
use std::time::Instant;
use unfolded_tabletop::agent_transport::{Reply, Transport};

#[cfg(test)]
use baseball_highlights_unfolded::{
    Seat,
    manager::{ChatMessage, CompanionStore, ConversationRecord, ManagerBinding},
};
#[cfg(test)]
use serde_json::json;
#[cfg(test)]
use std::path::PathBuf;
#[cfg(test)]
use unfolded_tabletop::agent_transport::{Protocol, Waker};

#[cfg(test)]
pub(super) struct ManagerConfig {
    pub(super) choice_socket: PathBuf,
    pub(super) talk_socket: PathBuf,
    pub(super) companion_path: PathBuf,
    pub(super) binding: ManagerBinding,
}

#[cfg(test)]
struct ChoiceProtocol;

#[cfg(test)]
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

#[cfg(test)]
struct TalkProtocol;

#[cfg(test)]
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

/// Bevy resource hosting the two isolated manager transports and hosts.
#[derive(Resource)]
pub(super) struct ManagerRuntime {
    choice_transport: Option<Transport>,
    talk_transport: Option<Transport>,
    choice_host: ChoiceHost<Reply>,
    talk_host: TalkHost<Reply>,
}

impl ManagerRuntime {
    #[cfg(test)]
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
        if config.choice_socket == config.talk_socket {
            return Err("Choice socket and public talk socket must be distinct paths.".into());
        }
        let series = game.observe(human_seat).series;
        let store = CompanionStore::open(&config.companion_path, &series, config.binding)?;
        let choice_transport =
            Transport::open(&config.choice_socket, ChoiceProtocol, waker.clone())
                .map_err(|error| format!("Could not open choice socket: {error}"))?;
        let talk_transport = Transport::open(&config.talk_socket, TalkProtocol, waker)
            .map_err(|error| format!("Could not open public talk socket: {error}"))?;
        Ok(Self {
            choice_transport: Some(choice_transport),
            talk_transport: Some(talk_transport),
            choice_host: ChoiceHost::new(opponent),
            talk_host: TalkHost::new(store),
        })
    }

    pub(super) fn waiting(&self) -> bool {
        self.choice_transport
            .as_ref()
            .is_some_and(Transport::waiting)
            || self.talk_transport.as_ref().is_some_and(Transport::waiting)
            || self.choice_host.has_held_choice()
    }

    #[cfg(test)]
    pub(super) fn human_say(&mut self, game: &Game, text: &str) -> Result<u64, String> {
        let snapshot = PublicSnapshot::from_game(game);
        let (exchange_id, answers) = self.talk_host.human_say(&snapshot, text, Instant::now())?;
        send_answers(answers);
        Ok(exchange_id)
    }

    #[cfg(test)]
    pub(super) fn set_muted(&mut self, game: &Game, muted: bool) -> Result<(), String> {
        let snapshot = PublicSnapshot::from_game(game);
        let answers = self.talk_host.set_muted(&snapshot, muted, Instant::now())?;
        send_answers(answers);
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn record(&self) -> &ConversationRecord {
        self.talk_host.record()
    }

    #[cfg(test)]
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
    }
}

impl Drop for ManagerRuntime {
    fn drop(&mut self) {
        self.close("The Baseball table closed.");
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
        let polled = runtime.talk_host.poll(&snapshot, now);
        send_answers(polled);
    }
}

fn send_answers(answers: Vec<(Reply, serde_json::Value)>) {
    for (reply, answer) in answers {
        reply.send(answer.to_string());
    }
}
