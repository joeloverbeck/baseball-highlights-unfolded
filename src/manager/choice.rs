use super::view::{ChoiceView, LegalOption, legal_options};
use crate::{Game, Observation, Refusal, Seat, Submission};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use unfolded_agent_players::seats::{
    self, ClaimRefused, Ended, Event, Holder, Joining, Pending, Refusal as SeatRefusal, Seats,
    Submitted, Told, Waiting,
};

/// The SF–NY table as the isolated choice authority reaches it.
///
/// The choice authority only observes the claimed club and commits legal choices
/// through `Game::submit`. The conversation authority never receives this trait.
pub trait Table {
    fn game(&self) -> &Game;
    fn settled(&self) -> bool;
    fn commit(&mut self, submission: Submission) -> Result<(), Refusal>;
}

/// One JSON answer paired with its transport reply handle.
pub type Answer<R> = (R, Value);

#[derive(Clone, Debug)]
struct Chosen {
    series: String,
    id: String,
    label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Applied,
    Held,
    Released,
}

impl Standing {
    fn word(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Held => "held",
            Self::Released => "released",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum ChoiceRequest {
    Join {
        club: Seat,
        #[serde(default)]
        player: Option<String>,
        #[serde(default)]
        session: Option<String>,
    },
    Observe {
        player: String,
    },
    Wait {
        player: String,
        #[serde(default)]
        timeout_seconds: Option<u64>,
    },
    Choose {
        player: String,
        series: String,
        revision: u64,
        id: String,
        #[serde(default)]
        wait: bool,
        #[serde(default)]
        timeout_seconds: Option<u64>,
    },
    Leave {
        player: String,
    },
}

struct ChooseArgs {
    player: String,
    series: String,
    revision: u64,
    id: String,
    wait: bool,
    timeout_seconds: Option<u64>,
}

struct FollowWait<R> {
    reply: R,
    following: (Chosen, Standing),
    timeout_seconds: Option<u64>,
}

fn find_legal_option(obs: &Observation, id: &str) -> Result<LegalOption, String> {
    if obs.decision.is_none() {
        return Err(Refusal::WrongSeat.to_string());
    }
    legal_options(obs)
        .into_iter()
        .find(|opt| opt.id == id)
        .ok_or_else(|| {
            format!(
                "Choice '{id}' is not legal for {} at revision {}.",
                obs.seat.abbreviation(),
                obs.revision
            )
        })
}

struct Rules<'a, T> {
    table: &'a mut T,
}

impl<T: Table> seats::Game for Rules<'_, T> {
    type Seat = Seat;
    type Choice = Chosen;

    fn revision(&self) -> u64 {
        self.table.game().revision()
    }

    fn settled(&self) -> bool {
        self.table.settled()
    }

    fn check(&self, seat: &Seat, choice: &Chosen) -> Result<(), String> {
        let obs = self.table.game().observe(*seat);
        if choice.series != obs.series {
            return Err(Refusal::WrongSeries.to_string());
        }
        find_legal_option(&obs, &choice.id).map(|_| ())
    }

    fn commit(&mut self, seat: &Seat, choice: &Chosen) -> Result<(), String> {
        let obs = self.table.game().observe(*seat);
        if choice.series != obs.series {
            return Err(Refusal::WrongSeries.to_string());
        }
        let option = find_legal_option(&obs, &choice.id)?;
        let mut submission = obs.submission(option.action);
        submission.series = choice.series.clone();
        self.table
            .commit(submission)
            .map_err(|error| error.to_string())
    }
}

/// Isolated choice authority for one opposing club, backed by `unfolded_agent_players::seats`.
///
/// Structurally carries NO conversation state, NO human chat text, and NO talk capabilities.
pub struct ChoiceHost<R> {
    opponent: Seat,
    seats: Seats<Seat, Chosen, R, (Chosen, Standing)>,
    /// Why the Choice seat ended once the World Series is decided, naming the result.
    over: Option<String>,
    /// The last table revision checked for a decided series.
    checked: Option<u64>,
}

impl<R> ChoiceHost<R> {
    pub fn new(opponent: Seat) -> Self {
        let mut seats = Seats::with_following([Seat::SanFrancisco, Seat::NewYork]);
        seats.hand_over(&opponent);
        Self {
            opponent,
            seats,
            over: None,
            checked: None,
        }
    }

    /// End the Choice seat once the table's series is decided, answering any held wait.
    ///
    /// The seat set's ended list is runtime state, so a host opened on a finished save
    /// learns the result here too, before any claim handling.
    fn finish<T: Table>(&mut self, table: &T) -> Vec<Answer<R>> {
        let revision = table.game().revision();
        if self.over.is_some() || self.checked == Some(revision) {
            return Vec::new();
        }
        self.checked = Some(revision);
        let observation = table.game().observe(self.opponent);
        let (Some(winner), Some(standing)) = (observation.series_winner, observation.standing)
        else {
            return Vec::new();
        };
        let reason = Refusal::SeriesOver {
            winner,
            wins: standing.wins,
        }
        .to_string();
        let ended = self.seats.take_back(&self.opponent, &reason);
        let answers = ended
            .and_then(|ended| ended.wait)
            .map(|wait| (wait, series_over(&reason)))
            .into_iter()
            .collect();
        self.over = Some(reason);
        answers
    }

    pub fn opponent(&self) -> Seat {
        self.opponent
    }

    pub fn holder(&self, seat: Seat) -> Holder {
        self.seats.holder(&seat)
    }

    pub fn choice_connected(&self) -> bool {
        matches!(self.holder(self.opponent), Holder::Session(_))
    }

    pub fn has_held_choice(&self) -> bool {
        self.seats
            .sessions()
            .any(|id| self.seats.held(id).is_some())
    }

    pub fn end_hung_up(&mut self, hung_up: impl Fn(&R) -> bool, now: Instant) {
        let _ = self.seats.end_hung_up(hung_up, now);
    }

    /// Receive one JSON-line request on the choice authority.
    #[must_use]
    pub fn receive<T: Table>(
        &mut self,
        table: &mut T,
        reply: R,
        line: &str,
        now: Instant,
    ) -> Vec<Answer<R>> {
        let request: ChoiceRequest = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                return vec![(
                    reply,
                    refused(format!(
                        "Invalid choice request: {error}. Allowed ops: join, observe, wait, choose, leave."
                    )),
                )];
            }
        };
        let mut answers = self.finish(table);
        if let Some(reason) = &self.over {
            let answer = match request {
                ChoiceRequest::Choose { .. } => {
                    let mut answer = refused(reason.as_str());
                    answer["series_over"] = json!(true);
                    answer
                }
                _ => series_over(reason),
            };
            answers.push((reply, answer));
            return answers;
        }
        answers.extend(self.receive_open(table, reply, request, now));
        answers
    }

    fn receive_open<T: Table>(
        &mut self,
        table: &mut T,
        reply: R,
        request: ChoiceRequest,
        now: Instant,
    ) -> Vec<Answer<R>> {
        match request {
            ChoiceRequest::Join {
                club,
                player,
                session,
            } => vec![(
                reply,
                self.join(
                    table,
                    club,
                    Joining {
                        identity: player.as_deref(),
                        session: session.as_deref(),
                    },
                    now,
                ),
            )],
            ChoiceRequest::Observe { player } => vec![(reply, self.observe(table, &player, now))],
            ChoiceRequest::Wait {
                player,
                timeout_seconds,
            } => self.wait(table, reply, &player, timeout_seconds, now),
            ChoiceRequest::Choose {
                player,
                series,
                revision,
                id,
                wait,
                timeout_seconds,
            } => self.choose(
                table,
                reply,
                ChooseArgs {
                    player,
                    series,
                    revision,
                    id,
                    wait,
                    timeout_seconds,
                },
                now,
            ),
            ChoiceRequest::Leave { player } => self.leave(reply, &player),
        }
    }

    fn settle_inner<T: Table>(&mut self, table: &mut T) {
        let revision = table.game().revision();
        if !self.seats.settle_due(revision, table.settled()) {
            return;
        }
        let mut rules = Rules { table };
        let settled = self.seats.settle(&mut rules);
        for item in settled {
            if let Some((_, standing)) = self.seats.following_mut(&item.identity) {
                *standing = if item.applied {
                    Standing::Applied
                } else {
                    Standing::Released
                };
            }
        }
    }

    /// Apply held choices once the table settles, or release stale ones.
    #[must_use]
    pub fn settle<T: Table>(&mut self, table: &mut T, now: Instant) -> Vec<Answer<R>> {
        let mut answers = self.finish(table);
        if self.over.is_none() {
            self.settle_inner(table);
        }
        answers.extend(self.poll(table, now));
        answers
    }

    /// Wake any waiting choice session whose decision is ready or whose wait elapsed, and
    /// end the Choice seat once the World Series is decided.
    #[must_use]
    pub fn poll<T: Table>(&mut self, table: &T, now: Instant) -> Vec<Answer<R>> {
        let mut answers = self.finish(table);
        let ids: Vec<String> = self.seats.sessions().map(str::to_owned).collect();
        for id in ids {
            let Some(&seat) = self.seats.seat(&id) else {
                continue;
            };
            let events: Vec<Event<()>> = if table.settled() && has_decision(table.game(), seat) {
                vec![Event::Decision(table.game().revision())]
            } else {
                Vec::new()
            };
            if let Some((reply, told, following)) = self.seats.tell_following(&id, events, now) {
                let view = ChoiceView::for_game(table.game(), seat);
                let attach_following = matches!(told, Told::Decision { .. } | Told::Elapsed);
                let mut answer = match told {
                    Told::Decision { again } => json!({
                        "status": "decision",
                        "again": again,
                        "club": seat.abbreviation(),
                        "series": view.public.series,
                        "revision": view.public.revision,
                        "view": view,
                    }),
                    Told::Released { released, again } => json!({
                        "status": "released",
                        "again": again,
                        "choice": {
                            "id": released.choice.id,
                            "label": released.choice.label,
                            "standing": Standing::Released.word(),
                        },
                        "label": released.choice.label,
                        "reason": format_seat_refusal(&released.why),
                        "series": view.public.series,
                        "revision": view.public.revision,
                        "view": view,
                    }),
                    Told::Elapsed => json!({
                        "status": "elapsed",
                        "club": seat.abbreviation(),
                        "series": view.public.series,
                        "revision": view.public.revision,
                        "view": view,
                    }),
                    Told::News(()) => unreachable!("choice host emits no auxiliary news"),
                };
                if attach_following && let Some((chosen, standing)) = following {
                    answer["choice"] = json!({
                        "id": chosen.id,
                        "label": chosen.label,
                        "standing": standing.word(),
                    });
                }
                answers.push((reply, answer));
            }
        }
        answers
    }

    /// Close all active choice sessions and answer their held waits.
    #[must_use]
    pub fn close(&mut self, reason: &str) -> Vec<Answer<R>> {
        let ended = self.seats.close(reason);
        ended_answers(ended, reason)
    }

    fn join<T: Table>(&mut self, table: &T, club: Seat, joining: Joining, now: Instant) -> Value {
        match self.seats.claim(&club, joining, now) {
            Ok(id) => {
                let view = ChoiceView::for_game(table.game(), club);
                if !view.options.is_empty() {
                    self.seats.told_in_answer(&id, view.public.revision);
                }
                json!({
                    "status": "joined",
                    "player": id,
                    "club": club.abbreviation(),
                    "series": view.public.series,
                    "revision": view.public.revision,
                    "view": view,
                })
            }
            Err(reason) => refused(format_claim_refusal(club, reason)),
        }
    }

    fn observe<T: Table>(&mut self, table: &T, player: &str, now: Instant) -> Value {
        let Some(&seat) = self.seats.seat(player) else {
            return unseated_or_ended(&self.seats, player);
        };
        self.seats.heard(player, now);
        let releases = self.seats.read(player);
        let view = ChoiceView::for_game(table.game(), seat);
        let mut answer = json!({
            "status": "observed",
            "club": seat.abbreviation(),
            "series": view.public.series,
            "revision": view.public.revision,
            "view": view,
        });
        if !releases.is_empty() {
            answer["released"] = json!(
                releases
                    .into_iter()
                    .map(|r| json!({
                        "choice": r.choice.id,
                        "label": r.choice.label,
                        "reason": format_seat_refusal(&r.why),
                    }))
                    .collect::<Vec<_>>()
            );
        }
        answer
    }

    fn wait<T: Table>(
        &mut self,
        table: &T,
        reply: R,
        player: &str,
        timeout_seconds: Option<u64>,
        now: Instant,
    ) -> Vec<Answer<R>> {
        let Some(&seat) = self.seats.seat(player) else {
            return vec![(reply, unseated_or_ended(&self.seats, player))];
        };
        let pending = if has_decision(table.game(), seat) {
            Pending::Decision(table.game().revision())
        } else {
            Pending::Nothing
        };
        let period = timeout_seconds.map(Duration::from_secs);
        let mut answers = Vec::new();
        match self.seats.wait(player, reply, period, pending, now) {
            Waiting::Held { replaced } => {
                if let Some(older) = replaced {
                    answers.push(replaced_wait_answer(older));
                }
                answers.extend(self.poll(table, now));
            }
            Waiting::Refused(reply) => {
                let view = ChoiceView::for_game(table.game(), seat);
                answers.push((
                    reply,
                    json!({
                        "status": "refused",
                        "error": "Your club already has a pending decision that was shown to you; choose or observe instead of waiting.",
                        "series": view.public.series,
                        "revision": view.public.revision,
                        "view": view,
                    }),
                ));
            }
        }
        answers
    }

    fn hold_following<T: Table>(
        &mut self,
        table: &T,
        player: &str,
        follow: FollowWait<R>,
        now: Instant,
    ) -> Result<Vec<Answer<R>>, R> {
        let period = follow.timeout_seconds.map(Duration::from_secs);
        match self.seats.wait_following(
            player,
            (follow.reply, follow.following),
            period,
            Pending::Nothing,
            now,
        ) {
            Waiting::Held { replaced } => {
                let mut answers = Vec::new();
                if let Some(older) = replaced {
                    answers.push(replaced_wait_answer(older));
                }
                answers.extend(self.poll(table, now));
                Ok(answers)
            }
            Waiting::Refused(returned) => Err(returned),
        }
    }

    fn choose<T: Table>(
        &mut self,
        table: &mut T,
        mut reply: R,
        args: ChooseArgs,
        now: Instant,
    ) -> Vec<Answer<R>> {
        self.settle_inner(table);
        let Some(&seat) = self.seats.seat(&args.player) else {
            return vec![(reply, unseated_or_ended(&self.seats, &args.player))];
        };
        self.seats.heard(&args.player, now);
        let obs = table.game().observe(seat);
        if args.series != obs.series {
            let mut answers = vec![(reply, refused(Refusal::WrongSeries.to_string()))];
            answers.extend(self.poll(table, now));
            return answers;
        }
        let label =
            find_legal_option(&obs, &args.id).map_or_else(|_| args.id.clone(), |opt| opt.label);
        let choice = Chosen {
            series: args.series,
            id: args.id.clone(),
            label: label.clone(),
        };
        let mut rules = Rules { table };
        let submitted = self
            .seats
            .submit(&args.player, args.revision, choice.clone(), &mut rules);
        let mut answers = Vec::new();
        match submitted {
            Submitted::Applied => {
                let following = (choice, Standing::Applied);
                self.seats.accepted_submission(&args.player, &following);
                let has_next = has_decision(table.game(), seat);
                if args.wait && !has_next {
                    match self.hold_following(
                        table,
                        &args.player,
                        FollowWait {
                            reply,
                            following,
                            timeout_seconds: args.timeout_seconds,
                        },
                        now,
                    ) {
                        Ok(held_answers) => {
                            answers.extend(held_answers);
                            return answers;
                        }
                        Err(returned) => reply = returned,
                    }
                }
                let view = ChoiceView::for_game(table.game(), seat);
                if !view.options.is_empty() {
                    self.seats
                        .told_in_answer(&args.player, view.public.revision);
                }
                answers.push((
                    reply,
                    json!({
                        "status": "chosen",
                        "choice": args.id,
                        "label": label,
                        "club": seat.abbreviation(),
                        "series": view.public.series,
                        "revision": view.public.revision,
                        "view": view,
                    }),
                ));
            }
            Submitted::Held => {
                let following = (choice, Standing::Held);
                self.seats.accepted_submission(&args.player, &following);
                if args.wait {
                    match self.hold_following(
                        table,
                        &args.player,
                        FollowWait {
                            reply,
                            following,
                            timeout_seconds: args.timeout_seconds,
                        },
                        now,
                    ) {
                        Ok(held_answers) => {
                            answers.extend(held_answers);
                            return answers;
                        }
                        Err(returned) => reply = returned,
                    }
                }
                let view = ChoiceView::for_game(table.game(), seat);
                answers.push((
                    reply,
                    json!({
                        "status": "held",
                        "choice": args.id,
                        "label": label,
                        "club": seat.abbreviation(),
                        "series": view.public.series,
                        "revision": view.public.revision,
                    }),
                ));
            }
            Submitted::Refused(why) => {
                answers.push((reply, refused(format_seat_refusal(&why))));
            }
        }
        answers.extend(self.poll(table, now));
        answers
    }

    fn leave(&mut self, reply: R, player: &str) -> Vec<Answer<R>> {
        let Some(ended) = self.seats.leave(player) else {
            return vec![(reply, unseated_or_ended(&self.seats, player))];
        };
        let mut answers = ended_answers(Some(ended), "You left the seat.");
        answers.push((reply, json!({ "status": "left" })));
        answers
    }
}

fn has_decision(game: &Game, seat: Seat) -> bool {
    game.observe(seat).decision.is_some()
}

fn replaced_wait_answer<R>(older: R) -> Answer<R> {
    (
        older,
        json!({
            "status": "replaced",
            "message": "A newer wait replaced this wait.",
        }),
    )
}

fn ended_answers<C, R>(
    ended: impl IntoIterator<Item = Ended<C, R>>,
    reason: &str,
) -> Vec<Answer<R>> {
    ended
        .into_iter()
        .filter_map(|item| {
            item.wait.map(|wait_reply| {
                (
                    wait_reply,
                    json!({
                        "status": "ended",
                        "reason": reason,
                    }),
                )
            })
        })
        .collect()
}

fn unseated_or_ended<C: Clone, R, F>(seats: &Seats<Seat, C, R, F>, player: &str) -> Value {
    if let Some(reason) = seats.ended(player) {
        json!({
            "status": "ended",
            "reason": reason,
        })
    } else {
        refused("Unseated manager identity: join the opposing club first.")
    }
}

fn format_claim_refusal(club: Seat, reason: ClaimRefused<Seat>) -> String {
    match reason {
        ClaimRefused::Humans => format!(
            "The human manages {}; only the opposing club can be claimed.",
            club.abbreviation()
        ),
        ClaimRefused::Held => format!("Another session already holds {}.", club.abbreviation()),
        ClaimRefused::Holds(held) => {
            format!("This identity already holds {}.", held.abbreviation())
        }
        ClaimRefused::SameSession(held) => {
            format!("This tool session already holds {}.", held.abbreviation())
        }
        _ => format!("Cannot claim {}.", club.abbreviation()),
    }
}

fn format_seat_refusal(why: &SeatRefusal) -> String {
    match why {
        SeatRefusal::Unseated => "Unseated manager identity.".into(),
        SeatRefusal::Stale { current } => {
            format!(
                "Outdated revision: the current revision is {current}. Observe before choosing."
            )
        }
        SeatRefusal::Game(message) => message.clone(),
    }
}

/// The ended answer once the World Series is decided: `reason` names the winner and score.
fn series_over(reason: &str) -> Value {
    json!({
        "status": "ended",
        "reason": reason,
        "series_over": true,
    })
}

fn refused(error: impl Into<String>) -> Value {
    json!({
        "status": "refused",
        "ok": false,
        "error": error.into(),
    })
}
