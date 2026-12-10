use super::{choice::Answer, view::PublicSnapshot};
use crate::Seat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fmt,
    io::ErrorKind,
    path::{self, Path, PathBuf},
    time::{Duration, Instant},
};
use unfolded_record_replacement::{lock_path, previous_path, save};

/// Maximum length of a single public Press Box message, in characters.
pub const LONGEST_MESSAGE: usize = 600;

/// How many of the latest Press Box messages a talk view carries beside every message of a
/// pending exchange. The whole conversation stays in the Press Box record and on the
/// desktop; the view stays readable in one answer across an eleven-game series (#304).
pub const RECENT_TALK: usize = 6;

/// Identity of the opposing manager bound to a series.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ManagerBinding {
    pub club: Seat,
    pub name: String,
    pub provider: String,
}

/// Human-readable display label for a manager provider identifier
/// (`"claude-code"` -> `"Claude Code"`, `"codex"` -> `"Codex"`).
pub fn provider_display_label(raw: &str) -> String {
    match raw {
        "claude-code" => "Claude Code".to_owned(),
        "codex" => "Codex".to_owned(),
        "" => "Manager".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Manager".to_owned(),
            }
        }
    }
}

/// Speaker of one public conversation entry.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    Human,
    Manager,
}

/// One persisted public conversation message.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ChatMessage {
    pub message_id: u64,
    pub exchange_id: u64,
    pub speaker: Speaker,
    pub club: Seat,
    pub name: String,
    pub text: String,
    pub baseball_revision: u64,
    #[serde(default)]
    pub delivered_while_muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark_id: Option<String>,
}

/// Failure reason when retrying or dismissing a pending exchange.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExchangeActionError {
    AlreadyAnswered(u64),
    Dismissed(u64),
    NotPending(u64),
    PersistenceFailed(String),
}

impl ExchangeActionError {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::AlreadyAnswered(_) => "duplicate_exchange",
            Self::Dismissed(_) => "dismissed_exchange",
            Self::NotPending(_) => "unknown_exchange",
            Self::PersistenceFailed(_) => "persistence_failed",
        }
    }
}

impl fmt::Display for ExchangeActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyAnswered(id) => write!(f, "Exchange {id} already received a reply."),
            Self::Dismissed(id) => write!(f, "Exchange {id} was dismissed."),
            Self::NotPending(id) => write!(f, "Exchange {id} is not pending."),
            Self::PersistenceFailed(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for ExchangeActionError {}

/// Delivery status of an unanswered human prompt.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    #[default]
    Pending,
    Uncertain,
}

/// One unanswered human prompt waiting for at most one manager reply.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PendingExchange {
    pub exchange_id: u64,
    pub prompt_message_id: u64,
    pub baseball_revision: u64,
    pub text: String,
    #[serde(default)]
    pub delivery_state: DeliveryState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_reason: Option<String>,
}

/// Companion conversation record persisted independently of `SeriesFormat`'s baseball replay.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ConversationRecord {
    pub series: String,
    pub manager: ManagerBinding,
    pub muted: bool,
    pub next_message_id: u64,
    pub next_exchange_id: u64,
    pub transcript: Vec<ChatMessage>,
    pub pending_exchanges: Vec<PendingExchange>,
    pub answered_exchanges: Vec<u64>,
    #[serde(default)]
    pub dismissed_exchanges: Vec<u64>,
    #[serde(default)]
    pub seen_remarks: Vec<String>,
}

impl ConversationRecord {
    fn new(series: String, manager: ManagerBinding) -> Self {
        Self {
            series,
            manager,
            muted: false,
            next_message_id: 1,
            next_exchange_id: 1,
            transcript: Vec::new(),
            pending_exchanges: Vec::new(),
            answered_exchanges: Vec::new(),
            dismissed_exchanges: Vec::new(),
            seen_remarks: Vec::new(),
        }
    }
}

/// Adjacent companion file path for a series save, leaving `series.json` and its sidecars untouched.
pub fn companion_path(series_path: &Path) -> PathBuf {
    let mut name = series_path.as_os_str().to_os_string();
    name.push(".manager.json");
    PathBuf::from(name)
}

struct CompanionFormat;

impl save::Format for CompanionFormat {
    type Payload = ConversationRecord;
    const LIMIT: u64 = 256 * 1024;

    fn identity(&self, _: &ConversationRecord) -> save::Identity {
        [
            ("game", "baseball-highlights-unfolded"),
            ("format", "manager-conversation-1"),
        ]
        .into_iter()
        .collect()
    }

    fn accepts(&self, identity: &save::Identity) -> bool {
        identity.get("game") == Some("baseball-highlights-unfolded")
            && identity.get("format") == Some("manager-conversation-1")
    }

    fn validate(&self, payload: &ConversationRecord) -> Result<(), String> {
        if payload.series.len() != 32
            || !payload.series.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("Invalid series identity in manager conversation record.".into());
        }
        if payload.manager.name.trim().is_empty() || payload.manager.provider.trim().is_empty() {
            return Err("Manager binding requires non-empty name and provider.".into());
        }
        if payload.next_message_id == 0 || payload.next_exchange_id == 0 {
            return Err("Conversation ID counters must start at 1.".into());
        }
        let mut last_msg = 0u64;
        for msg in &payload.transcript {
            if msg.message_id <= last_msg || msg.message_id >= payload.next_message_id {
                return Err("Transcript message IDs must be strictly increasing.".into());
            }
            if msg.exchange_id == 0 || msg.exchange_id >= payload.next_exchange_id {
                return Err("Transcript exchange ID is out of range.".into());
            }
            if let Some(key) = &msg.remark_id
                && key.trim().is_empty()
            {
                return Err("Transcript remark IDs must be non-empty.".into());
            }
            last_msg = msg.message_id;
        }
        let answered: BTreeSet<u64> = payload.answered_exchanges.iter().copied().collect();
        if answered.len() != payload.answered_exchanges.len() {
            return Err("Answered exchange IDs must be unique.".into());
        }
        let mut dismissed = BTreeSet::new();
        for &exchange_id in &payload.dismissed_exchanges {
            if exchange_id == 0 || exchange_id >= payload.next_exchange_id {
                return Err("Dismissed exchange ID is out of range.".into());
            }
            if !dismissed.insert(exchange_id) {
                return Err("Dismissed exchange IDs must be unique.".into());
            }
            if answered.contains(&exchange_id) {
                return Err("An exchange cannot be both answered and dismissed.".into());
            }
        }
        let mut pending = BTreeSet::new();
        for ex in &payload.pending_exchanges {
            if ex.exchange_id == 0 || ex.exchange_id >= payload.next_exchange_id {
                return Err("Pending exchange ID is out of range.".into());
            }
            if !pending.insert(ex.exchange_id) {
                return Err("Pending exchange IDs must be unique.".into());
            }
            if answered.contains(&ex.exchange_id) {
                return Err("An exchange cannot be both pending and answered.".into());
            }
            if dismissed.contains(&ex.exchange_id) {
                return Err("An exchange cannot be both pending and dismissed.".into());
            }
        }
        let mut seen_remarks = BTreeSet::new();
        for key in &payload.seen_remarks {
            if key.trim().is_empty() {
                return Err("Seen remark IDs must be non-empty.".into());
            }
            if !seen_remarks.insert(key.as_str()) {
                return Err("Seen remark IDs must be unique.".into());
            }
        }
        Ok(())
    }
}

/// Persistence handle for the companion conversation record via `unfolded_record_replacement::save`.
pub struct CompanionStore {
    path: PathBuf,
    baseline: save::Baseline,
    record: ConversationRecord,
}

impl CompanionStore {
    /// Read an existing companion record without modifying or locking any file.
    pub fn inspect(path: impl AsRef<Path>) -> Result<Option<ConversationRecord>, String> {
        save::load(&CompanionFormat, path.as_ref())
            .map(|loaded| loaded.map(|(record, _)| record))
            .map_err(|error| format!("Could not load manager conversation record. {error}"))
    }

    /// Read the companion record that `--recover-from` would load (`original_companion`,
    /// falling back to `original_companion.previous`), without modifying any file.
    pub fn inspect_recoverable(
        original_companion: &Path,
    ) -> Result<Option<ConversationRecord>, String> {
        let orig_exists = std::fs::symlink_metadata(original_companion).is_ok();
        let prev_exists = std::fs::symlink_metadata(previous_path(original_companion)).is_ok();
        if !orig_exists && !prev_exists {
            return Ok(None);
        }
        load_recoverable_companion(original_companion, None).map(Some)
    }

    /// Open an existing companion record bound to `series`, or create one with `binding`.
    pub fn open(
        path: impl AsRef<Path>,
        series: &str,
        binding: ManagerBinding,
    ) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        let (record, baseline) = match save::load(&CompanionFormat, &path)
            .map_err(|error| format!("Could not load manager conversation record. {error}"))?
        {
            Some((record, baseline)) => {
                if record.series != series {
                    return Err("Manager conversation record belongs to a different series.".into());
                }
                if record.manager.club != binding.club {
                    return Err("Manager conversation record belongs to the other club.".into());
                }
                if record.manager.provider != binding.provider {
                    return Err(format!(
                        "Manager conversation record belongs to provider '{}' ({}, {}), not '{}'.",
                        record.manager.provider,
                        record.manager.name,
                        record.manager.club.abbreviation(),
                        binding.provider,
                    ));
                }
                (record, baseline)
            }
            None => {
                let record = ConversationRecord::new(series.to_owned(), binding);
                let mut baseline = save::Baseline::default();
                save::write(
                    &CompanionFormat,
                    &path,
                    &mut baseline,
                    &record,
                    save::Write::Create,
                )
                .map_err(|error| {
                    format!("Could not create manager conversation record. {error}")
                })?;
                (record, baseline)
            }
        };
        Ok(Self {
            path,
            baseline,
            record,
        })
    }

    /// Preflight companion recovery before creating a recovered baseball save.
    ///
    /// Verifies `dest_companion` and `dest_companion.previous` are unused and distinct
    /// from `original_companion`, and—when either `original_companion` or
    /// `original_companion.previous` exists—verifies at least one valid companion record
    /// can be loaded without modifying any original file.
    pub fn preflight_recover(
        original_companion: &Path,
        dest_companion: &Path,
    ) -> Result<(), String> {
        ensure_unused_companion_destination(original_companion, dest_companion)?;
        let orig_exists = std::fs::symlink_metadata(original_companion).is_ok();
        let prev_exists = std::fs::symlink_metadata(previous_path(original_companion)).is_ok();
        if orig_exists || prev_exists {
            let _ = load_recoverable_companion(original_companion, None)?;
        }
        Ok(())
    }

    /// Recover the companion conversation record into an unused destination path, leaving
    /// `original_companion` and `original_companion.previous` byte-for-byte untouched.
    ///
    /// Loads `original_companion` first so all entries committed at
    /// `baseball_revision <= max_baseball_revision` survive pure-baseball rollbacks;
    /// falls back to `original_companion.previous` only when `original_companion` is
    /// missing or fails validation. Trims to `baseball_revision <= max_baseball_revision`
    /// before writing once with `save::Write::Create` so no spurious
    /// `dest_companion.previous` is created.
    pub fn recover(
        original_companion: &Path,
        dest_companion: &Path,
        expected_series: &str,
        max_baseball_revision: u64,
    ) -> Result<Self, String> {
        ensure_unused_companion_destination(original_companion, dest_companion)?;
        let record = load_recoverable_companion(original_companion, Some(expected_series))?;
        let trimmed = trim_record_to_revision(&record, max_baseball_revision);
        let mut baseline = save::Baseline::default();
        save::write(
            &CompanionFormat,
            dest_companion,
            &mut baseline,
            &trimmed,
            save::Write::Create,
        )
        .map_err(|error| {
            format!("Could not create recovered manager conversation record. {error}")
        })?;
        Ok(Self {
            path: dest_companion.to_path_buf(),
            baseline,
            record: trimmed,
        })
    }

    pub fn record(&self) -> &ConversationRecord {
        &self.record
    }

    fn persist(&mut self, next: ConversationRecord) -> Result<(), String> {
        save::write(
            &CompanionFormat,
            &self.path,
            &mut self.baseline,
            &next,
            save::Write::Replace,
        )
        .map_err(|error| format!("Could not save manager conversation record. {error}"))?;
        self.record = next;
        Ok(())
    }
}

/// Public-only view served by the isolated conversation authority.
#[derive(Clone, Debug, Serialize)]
pub struct PublicTalkView<'a> {
    pub manager: &'a ManagerBinding,
    pub game: &'a PublicSnapshot,
    pub conversation: ConversationView<'a>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConversationView<'a> {
    pub muted: bool,
    /// How many earlier messages the view leaves out of `transcript`.
    #[serde(skip_serializing_if = "is_zero")]
    pub earlier_messages: usize,
    /// The latest [`RECENT_TALK`] messages and every message of a pending exchange, in order.
    pub transcript: Vec<&'a ChatMessage>,
    pub pending_exchanges: &'a [PendingExchange],
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum TalkRequest {
    Join {
        #[serde(default)]
        session_id: Option<String>,
    },
    Observe {
        session: String,
    },
    Wait {
        session: String,
        #[serde(default)]
        timeout_seconds: Option<u64>,
    },
    Reply {
        session: String,
        exchange_id: u64,
        text: String,
        #[serde(default)]
        wait: bool,
        #[serde(default)]
        timeout_seconds: Option<u64>,
    },
    Remark {
        session: String,
        #[serde(default)]
        remark_id: Option<String>,
        text: String,
        #[serde(default)]
        wait: bool,
        #[serde(default)]
        timeout_seconds: Option<u64>,
    },
    Leave {
        session: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum HumanTalkRequest {
    Status {},
    Transcript {},
    Say {
        text: String,
    },
    WaitReply {
        exchange_id: u64,
        #[serde(default)]
        timeout_seconds: Option<u64>,
    },
    Retry {
        exchange_id: u64,
    },
    Dismiss {
        exchange_id: u64,
    },
    Mute {},
    Unmute {},
}

struct ReplyArgs {
    session: String,
    exchange_id: u64,
    text: String,
    wait: bool,
    timeout_seconds: Option<u64>,
}

struct RemarkArgs {
    session: String,
    remark_id: Option<String>,
    text: String,
    wait: bool,
    timeout_seconds: Option<u64>,
}

#[derive(Clone, Copy)]
enum TalkMetaKind {
    Replied,
    Remarked,
}

#[derive(Clone, Copy)]
struct RepliedMeta {
    kind: TalkMetaKind,
    exchange_id: u64,
    message_id: u64,
    delivered_while_muted: bool,
}

struct TalkWait<R> {
    reply: R,
    deadline: Option<Instant>,
    replied: Option<RepliedMeta>,
}

struct HumanReplyWait<R> {
    exchange_id: u64,
    reply: R,
    deadline: Option<Instant>,
}

struct ActiveSession<R> {
    id: String,
    tool_session: Option<String>,
    wait: Option<TalkWait<R>>,
    /// Pending exchange IDs the client has demonstrably read via `observe`.
    read_exchanges: BTreeSet<u64>,
    /// Pending exchange IDs already told in a `wait` answer (may be unread if interrupted).
    told_exchanges: BTreeSet<u64>,
}

/// Isolated public conversation authority for one opposing manager.
///
/// Structurally carries NO `Game`, NO `Table`, NO `ChoiceHost`, NO save path to `series.json`,
/// and NO private club state. Every operation receives only `&PublicSnapshot`.
pub struct TalkHost<R> {
    store: CompanionStore,
    active: Option<ActiveSession<R>>,
    superseded: Vec<String>,
    human_waits: Vec<HumanReplyWait<R>>,
}

impl<R> TalkHost<R> {
    pub fn new(mut store: CompanionStore) -> Self {
        // Any persisted Pending exchange surviving a restart/interruption has uncertain delivery.
        if store
            .record()
            .pending_exchanges
            .iter()
            .any(|ex| ex.delivery_state == DeliveryState::Pending)
        {
            let mut next = store.record().clone();
            for ex in &mut next.pending_exchanges {
                if ex.delivery_state == DeliveryState::Pending {
                    ex.delivery_state = DeliveryState::Uncertain;
                    ex.uncertain_reason =
                        Some("Table reopened with an unanswered message; retry or dismiss.".into());
                }
            }
            if store.persist(next.clone()).is_err() {
                store.record = next;
            }
        }
        Self {
            store,
            active: None,
            superseded: Vec::new(),
            human_waits: Vec::new(),
        }
    }

    pub fn record(&self) -> &ConversationRecord {
        self.store.record()
    }

    pub fn talk_connected(&self) -> bool {
        self.active.is_some()
    }

    /// Pending exchanges currently marked as uncertain delivery.
    pub fn uncertain_exchanges(&self) -> Vec<&PendingExchange> {
        self.store
            .record()
            .pending_exchanges
            .iter()
            .filter(|ex| ex.delivery_state == DeliveryState::Uncertain)
            .collect()
    }

    /// Messages currently visible in the live feed: while muted, replies that arrived
    /// while muted stay suppressed until unmuted.
    pub fn visible_transcript(&self) -> Vec<&ChatMessage> {
        let muted = self.store.record().muted;
        self.store
            .record()
            .transcript
            .iter()
            .filter(|msg| !muted || !msg.delivered_while_muted)
            .collect()
    }

    /// Explicitly mark one pending exchange as having uncertain delivery.
    pub fn mark_uncertain(
        &mut self,
        exchange_id: u64,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        let reason = reason.into();
        let mut next = self.store.record().clone();
        let Some(ex) = next
            .pending_exchanges
            .iter_mut()
            .find(|ex| ex.exchange_id == exchange_id)
        else {
            return Err(format!("Exchange {exchange_id} is not pending."));
        };
        ex.delivery_state = DeliveryState::Uncertain;
        ex.uncertain_reason = Some(reason);
        self.store.persist(next)
    }

    fn mark_exchanges_uncertain(&mut self, ids: &BTreeSet<u64>, reason: &str) {
        if ids.is_empty() {
            return;
        }
        let mut next = self.store.record().clone();
        let mut changed = false;
        for ex in &mut next.pending_exchanges {
            if ids.contains(&ex.exchange_id) && ex.delivery_state == DeliveryState::Pending {
                ex.delivery_state = DeliveryState::Uncertain;
                ex.uncertain_reason = Some(reason.to_owned());
                changed = true;
            }
        }
        if changed && self.store.persist(next.clone()).is_err() {
            self.store.record = next;
        }
    }

    fn mark_all_pending_uncertain(&mut self, reason: &str) {
        let ids: BTreeSet<u64> = self
            .store
            .record()
            .pending_exchanges
            .iter()
            .filter(|ex| ex.delivery_state == DeliveryState::Pending)
            .map(|ex| ex.exchange_id)
            .collect();
        self.mark_exchanges_uncertain(&ids, reason);
    }

    pub fn end_hung_up(&mut self, hung_up: impl Fn(&R) -> bool) {
        let mut dropped_ids = BTreeSet::new();
        if let Some(session) = &mut self.active
            && session
                .wait
                .as_ref()
                .is_some_and(|wait| hung_up(&wait.reply))
        {
            session.wait = None;
            dropped_ids.extend(session.told_exchanges.iter().copied());
            dropped_ids.extend(session.read_exchanges.iter().copied());
        }
        if !dropped_ids.is_empty() {
            self.mark_exchanges_uncertain(
                &dropped_ids,
                "The opposing manager talk connection dropped before replying.",
            );
        }
        self.human_waits.retain(|wait| !hung_up(&wait.reply));
    }

    /// Reset an uncertain/pending exchange back to `Pending` under the SAME `exchange_id`
    /// and wake a waiting talk client so duplicate replies stay structurally impossible.
    pub fn retry_exchange(
        &mut self,
        public: &PublicSnapshot,
        exchange_id: u64,
        now: Instant,
    ) -> Result<Vec<Answer<R>>, ExchangeActionError> {
        let record = self.store.record();
        if record.answered_exchanges.contains(&exchange_id) {
            return Err(ExchangeActionError::AlreadyAnswered(exchange_id));
        }
        if record.dismissed_exchanges.contains(&exchange_id) {
            return Err(ExchangeActionError::Dismissed(exchange_id));
        }
        let mut next = record.clone();
        let Some(ex) = next
            .pending_exchanges
            .iter_mut()
            .find(|ex| ex.exchange_id == exchange_id)
        else {
            return Err(ExchangeActionError::NotPending(exchange_id));
        };
        ex.delivery_state = DeliveryState::Pending;
        ex.uncertain_reason = None;
        self.store
            .persist(next)
            .map_err(ExchangeActionError::PersistenceFailed)?;
        if let Some(active) = self.active.as_mut() {
            active.read_exchanges.remove(&exchange_id);
            active.told_exchanges.remove(&exchange_id);
        }
        Ok(self.poll(public, now))
    }

    /// Dismiss a pending/uncertain exchange so it is removed from pending exchanges and any
    /// late reply to `exchange_id` is refused with `reason: "dismissed_exchange"`.
    pub fn dismiss_exchange(
        &mut self,
        _public: &PublicSnapshot,
        exchange_id: u64,
    ) -> Result<Vec<Answer<R>>, ExchangeActionError> {
        let record = self.store.record();
        if record.answered_exchanges.contains(&exchange_id) {
            return Err(ExchangeActionError::AlreadyAnswered(exchange_id));
        }
        if record.dismissed_exchanges.contains(&exchange_id) {
            return Err(ExchangeActionError::Dismissed(exchange_id));
        }
        let Some(pos) = record
            .pending_exchanges
            .iter()
            .position(|ex| ex.exchange_id == exchange_id)
        else {
            return Err(ExchangeActionError::NotPending(exchange_id));
        };
        let mut next = record.clone();
        next.pending_exchanges.remove(pos);
        next.dismissed_exchanges.push(exchange_id);
        self.store
            .persist(next)
            .map_err(ExchangeActionError::PersistenceFailed)?;
        if let Some(active) = self.active.as_mut() {
            active.read_exchanges.remove(&exchange_id);
            active.told_exchanges.remove(&exchange_id);
        }
        let mut answers = Vec::new();
        let waits = std::mem::take(&mut self.human_waits);
        let mut remaining = Vec::with_capacity(waits.len());
        for wait in waits {
            if wait.exchange_id == exchange_id {
                answers.push((
                    wait.reply,
                    refused(
                        "dismissed_exchange",
                        format!("Exchange {exchange_id} was dismissed."),
                    ),
                ));
            } else {
                remaining.push(wait);
            }
        }
        self.human_waits = remaining;
        Ok(answers)
    }

    /// Record a human message in the public conversation (never altering baseball state)
    /// and wake a waiting talk client when unmuted.
    pub fn human_say(
        &mut self,
        public: &PublicSnapshot,
        text: &str,
        now: Instant,
    ) -> Result<(u64, Vec<Answer<R>>), String> {
        let cleaned = clean_message(text)?;
        let mut next = self.store.record().clone();
        let message_id = next.next_message_id;
        let exchange_id = next.next_exchange_id;
        next.next_message_id += 1;
        next.next_exchange_id += 1;
        let human_club = next.manager.club.opponent();
        next.transcript.push(ChatMessage {
            message_id,
            exchange_id,
            speaker: Speaker::Human,
            club: human_club,
            name: format!("{} Manager", human_club.abbreviation()),
            text: cleaned.clone(),
            baseball_revision: public.public.revision,
            delivered_while_muted: false,
            remark_id: None,
        });
        next.pending_exchanges.push(PendingExchange {
            exchange_id,
            prompt_message_id: message_id,
            baseball_revision: public.public.revision,
            text: cleaned,
            delivery_state: DeliveryState::Pending,
            uncertain_reason: None,
        });
        self.store.persist(next)?;
        let woken = self.poll(public, now);
        Ok((exchange_id, woken))
    }

    /// Toggle the persistent mute setting. Unmuting wakes a waiting talk client if an
    /// unanswered exchange is pending.
    pub fn set_muted(
        &mut self,
        public: &PublicSnapshot,
        muted: bool,
        now: Instant,
    ) -> Result<Vec<Answer<R>>, String> {
        if self.store.record().muted != muted {
            let mut next = self.store.record().clone();
            next.muted = muted;
            self.store.persist(next)?;
        }
        Ok(self.poll(public, now))
    }

    /// Receive one JSON-line request on the isolated public talk authority.
    #[must_use]
    pub fn receive(
        &mut self,
        public: &PublicSnapshot,
        reply: R,
        line: &str,
        now: Instant,
    ) -> Vec<Answer<R>> {
        let raw: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(_) => {
                return vec![(
                    reply,
                    refused(
                        "invalid_json",
                        "Public talk request must be valid JSON with op: join, observe, wait, reply, remark, or leave.",
                    ),
                )];
            }
        };
        let op = raw.get("op").and_then(Value::as_str);
        if !matches!(
            op,
            Some("join" | "observe" | "wait" | "reply" | "remark" | "leave")
        ) {
            return vec![(
                reply,
                refused(
                    "unsupported_operation",
                    "Public talk authority only supports join, observe, wait, reply, remark, and leave; game actions are unavailable here.",
                ),
            )];
        }
        let request: TalkRequest = match serde_json::from_value(raw) {
            Ok(request) => request,
            Err(error) => {
                return vec![(
                    reply,
                    refused(
                        "invalid_request",
                        format!("Invalid public talk request: {error}"),
                    ),
                )];
            }
        };
        match request {
            TalkRequest::Join { session_id } => self.join(public, reply, session_id),
            TalkRequest::Observe { session } => vec![(reply, self.observe(public, &session))],
            TalkRequest::Wait {
                session,
                timeout_seconds,
            } => self.wait(public, reply, &session, timeout_seconds, now),
            TalkRequest::Reply {
                session,
                exchange_id,
                text,
                wait,
                timeout_seconds,
            } => self.reply(
                public,
                reply,
                ReplyArgs {
                    session,
                    exchange_id,
                    text,
                    wait,
                    timeout_seconds,
                },
                now,
            ),
            TalkRequest::Remark {
                session,
                remark_id,
                text,
                wait,
                timeout_seconds,
            } => self.remark(
                public,
                reply,
                RemarkArgs {
                    session,
                    remark_id,
                    text,
                    wait,
                    timeout_seconds,
                },
                now,
            ),
            TalkRequest::Leave { session } => self.leave(reply, &session),
        }
    }

    /// Receive one JSON-line request on the owner-only `human-talk.sock` terminal channel.
    ///
    /// Never wire this method to `talk.sock` or `choice.sock`.
    #[must_use]
    pub fn receive_human(
        &mut self,
        public: &PublicSnapshot,
        reply: R,
        line: &str,
        now: Instant,
    ) -> Vec<Answer<R>> {
        let request: HumanTalkRequest = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                return vec![(
                    reply,
                    refused(
                        "invalid_request",
                        format!(
                            "Invalid human talk request: {error}. Allowed ops: status, transcript, say, wait_reply, retry, dismiss, mute, unmute."
                        ),
                    ),
                )];
            }
        };
        match request {
            HumanTalkRequest::Status {} => {
                let record = self.store.record();
                let talk_connected = self.active.is_some();
                let talk_tool_session = self
                    .active
                    .as_ref()
                    .and_then(|active| active.tool_session.as_deref());
                let uncertain = self.uncertain_exchanges();
                vec![(
                    reply,
                    json!({
                        "status": "ok",
                        "manager": record.manager,
                        "series": record.series,
                        "baseball_revision": public.public.revision,
                        "muted": record.muted,
                        "pending_exchanges": record.pending_exchanges,
                        "uncertain_exchanges": uncertain,
                        "dismissed_exchanges": record.dismissed_exchanges,
                        "talk_connected": talk_connected,
                        "talk_tool_session": talk_tool_session,
                        "transcript_len": record.transcript.len(),
                    }),
                )]
            }
            HumanTalkRequest::Transcript {} => {
                let record = self.store.record();
                let visible = self.visible_transcript();
                let uncertain = self.uncertain_exchanges();
                vec![(
                    reply,
                    json!({
                        "status": "ok",
                        "muted": record.muted,
                        "transcript": record.transcript,
                        "visible_transcript": visible,
                        "pending_exchanges": record.pending_exchanges,
                        "uncertain_exchanges": uncertain,
                        "dismissed_exchanges": record.dismissed_exchanges,
                    }),
                )]
            }
            HumanTalkRequest::Say { text } => match self.human_say(public, &text, now) {
                Ok((exchange_id, woken)) => {
                    let mut answers = vec![(
                        reply,
                        json!({
                            "status": "sent",
                            "exchange_id": exchange_id,
                            "baseball_revision": public.public.revision,
                        }),
                    )];
                    answers.extend(woken);
                    answers
                }
                Err(error) => vec![(reply, refused("invalid_message", error))],
            },
            HumanTalkRequest::WaitReply {
                exchange_id,
                timeout_seconds,
            } => self.human_wait_reply(reply, exchange_id, timeout_seconds, now),
            HumanTalkRequest::Retry { exchange_id } => {
                match self.retry_exchange(public, exchange_id, now) {
                    Ok(woken) => {
                        let mut answers = vec![(
                            reply,
                            json!({
                                "status": "retried",
                                "exchange_id": exchange_id,
                                "baseball_revision": public.public.revision,
                            }),
                        )];
                        answers.extend(woken);
                        answers
                    }
                    Err(error) => vec![(reply, refused(error.reason(), error.to_string()))],
                }
            }
            HumanTalkRequest::Dismiss { exchange_id } => {
                match self.dismiss_exchange(public, exchange_id) {
                    Ok(woken) => {
                        let mut answers = vec![(
                            reply,
                            json!({
                                "status": "dismissed",
                                "exchange_id": exchange_id,
                                "baseball_revision": public.public.revision,
                            }),
                        )];
                        answers.extend(woken);
                        answers
                    }
                    Err(error) => vec![(reply, refused(error.reason(), error.to_string()))],
                }
            }
            HumanTalkRequest::Mute {} => match self.set_muted(public, true, now) {
                Ok(woken) => {
                    let mut answers = vec![(reply, json!({ "status": "ok", "muted": true }))];
                    answers.extend(woken);
                    answers
                }
                Err(error) => vec![(reply, refused("persistence_failed", error))],
            },
            HumanTalkRequest::Unmute {} => match self.set_muted(public, false, now) {
                Ok(woken) => {
                    let mut answers = vec![(reply, json!({ "status": "ok", "muted": false }))];
                    answers.extend(woken);
                    answers
                }
                Err(error) => vec![(reply, refused("persistence_failed", error))],
            },
        }
    }

    fn manager_reply_for(&self, exchange_id: u64) -> Option<&ChatMessage> {
        self.store
            .record()
            .transcript
            .iter()
            .find(|msg| msg.exchange_id == exchange_id && msg.speaker == Speaker::Manager)
    }

    fn visible_reply_for(&self, exchange_id: u64) -> Option<&ChatMessage> {
        let muted = self.store.record().muted;
        self.manager_reply_for(exchange_id)
            .filter(|msg| !muted || !msg.delivered_while_muted)
    }

    fn human_wait_reply(
        &mut self,
        reply: R,
        exchange_id: u64,
        timeout_seconds: Option<u64>,
        now: Instant,
    ) -> Vec<Answer<R>> {
        if let Some(manager_reply) = self.visible_reply_for(exchange_id).cloned() {
            return vec![(reply, human_replied_answer(exchange_id, &manager_reply))];
        }
        if self
            .store
            .record()
            .dismissed_exchanges
            .contains(&exchange_id)
        {
            return vec![(
                reply,
                refused(
                    "dismissed_exchange",
                    format!("Exchange {exchange_id} was dismissed."),
                ),
            )];
        }
        let known = self.manager_reply_for(exchange_id).is_some()
            || self
                .store
                .record()
                .pending_exchanges
                .iter()
                .any(|ex| ex.exchange_id == exchange_id);
        if !known {
            return vec![(
                reply,
                refused(
                    "unknown_exchange",
                    format!("Exchange {exchange_id} is neither pending nor answered."),
                ),
            )];
        }
        let deadline = timeout_deadline(timeout_seconds, now);
        if deadline.is_some_and(|limit| now >= limit) {
            return vec![(
                reply,
                json!({
                    "status": "elapsed",
                    "exchange_id": exchange_id,
                }),
            )];
        }
        self.human_waits.push(HumanReplyWait {
            exchange_id,
            reply,
            deadline,
        });
        Vec::new()
    }

    fn poll_human_waits(&mut self, now: Instant, check_deadlines: bool) -> Vec<Answer<R>> {
        let mut answers = Vec::new();
        let waits = std::mem::take(&mut self.human_waits);
        let mut remaining = Vec::with_capacity(waits.len());
        for wait in waits {
            if let Some(manager_reply) = self.visible_reply_for(wait.exchange_id).cloned() {
                answers.push((
                    wait.reply,
                    human_replied_answer(wait.exchange_id, &manager_reply),
                ));
            } else if check_deadlines && wait.deadline.is_some_and(|deadline| now >= deadline) {
                answers.push((
                    wait.reply,
                    json!({
                        "status": "elapsed",
                        "exchange_id": wait.exchange_id,
                    }),
                ));
            } else {
                remaining.push(wait);
            }
        }
        self.human_waits = remaining;
        answers
    }

    /// Wake a waiting talk client when unmuted and an unread pending exchange is ready,
    /// deliver any newly visible replies to human `wait_reply` waiters, or elapse timed-out waits.
    #[must_use]
    pub fn poll(&mut self, public: &PublicSnapshot, now: Instant) -> Vec<Answer<R>> {
        let mut answers = Vec::new();
        let muted = self.store.record().muted;
        let next_exchange = (!muted).then(|| {
            let active = self.active.as_ref()?;
            self.store
                .record()
                .pending_exchanges
                .iter()
                .find(|ex| !active.read_exchanges.contains(&ex.exchange_id))
                .cloned()
        });
        if let Some(session) = self.active.as_mut() {
            if let Some(Some(exchange)) = next_exchange {
                if let Some(wait) = session.wait.take() {
                    let again = !session.told_exchanges.insert(exchange.exchange_id);
                    let view = public_view(self.store.record(), public);
                    let mut answer = json!({
                        "status": "exchange",
                        "again": again,
                        "exchange": exchange,
                        "view": view,
                    });
                    attach_replied_meta(&mut answer, wait.replied);
                    answers.push((wait.reply, answer));
                }
            } else {
                let elapsed = session
                    .wait
                    .as_ref()
                    .and_then(|wait| wait.deadline)
                    .is_some_and(|deadline| now >= deadline);
                if elapsed && let Some(wait) = session.wait.take() {
                    let view = public_view(self.store.record(), public);
                    let mut answer = json!({
                        "status": "elapsed",
                        "view": view,
                    });
                    attach_replied_meta(&mut answer, wait.replied);
                    answers.push((wait.reply, answer));
                }
            }
        }
        answers.extend(self.poll_human_waits(now, true));
        answers
    }

    /// Close the active talk session and answer any held waits.
    #[must_use]
    pub fn close(&mut self, reason: &str) -> Vec<Answer<R>> {
        self.mark_all_pending_uncertain("The table closed before a reply arrived.");
        let mut answers: Vec<Answer<R>> = self.retire_active(false, reason).into_iter().collect();
        for wait in self.human_waits.drain(..) {
            answers.push((
                wait.reply,
                json!({
                    "status": "ended",
                    "reason": reason,
                }),
            ));
        }
        answers
    }

    fn retire_active(&mut self, supersede: bool, reason: &str) -> Option<Answer<R>> {
        let previous = self.active.take()?;
        if supersede {
            self.superseded.push(previous.id);
        }
        previous.wait.map(|wait| {
            let status = if supersede { "superseded" } else { "ended" };
            (
                wait.reply,
                json!({
                    "status": status,
                    "reason": reason,
                }),
            )
        })
    }

    fn join(
        &mut self,
        public: &PublicSnapshot,
        reply: R,
        tool_session: Option<String>,
    ) -> Vec<Answer<R>> {
        let mut answers: Vec<Answer<R>> = self
            .retire_active(
                true,
                "A newer public talk connection superseded this session.",
            )
            .into_iter()
            .collect();
        let id = fresh_token();
        self.active = Some(ActiveSession {
            id: id.clone(),
            tool_session,
            wait: None,
            read_exchanges: BTreeSet::new(),
            told_exchanges: BTreeSet::new(),
        });
        let view = public_view(self.store.record(), public);
        answers.push((
            reply,
            json!({
                "status": "joined",
                "session": id,
                "view": view,
            }),
        ));
        answers
    }

    fn check_session(&self, session: &str) -> Result<(), Value> {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.id == session)
        {
            return Ok(());
        }
        if self.superseded.iter().any(|old| old == session) {
            return Err(refused(
                "superseded_connection",
                "Late request disregarded: this talk connection was superseded by a newer session.",
            ));
        }
        Err(refused(
            "unseated",
            "Unauthenticated talk session: join the public conversation first.",
        ))
    }

    fn observe(&mut self, public: &PublicSnapshot, session: &str) -> Value {
        if let Err(refusal) = self.check_session(session) {
            return refusal;
        }
        if !self.store.record().muted
            && let Some(active) = self.active.as_mut()
        {
            for ex in &self.store.record().pending_exchanges {
                active.read_exchanges.insert(ex.exchange_id);
            }
        }
        let view = public_view(self.store.record(), public);
        json!({
            "status": "observed",
            "view": view,
        })
    }

    fn hold_talk_wait(
        &mut self,
        public: &PublicSnapshot,
        wait: TalkWait<R>,
        now: Instant,
    ) -> Vec<Answer<R>> {
        let mut answers = Vec::new();
        if let Some(active) = self.active.as_mut()
            && let Some(older) = active.wait.replace(wait)
        {
            answers.push((
                older.reply,
                json!({
                    "status": "replaced",
                    "message": "A newer talk wait replaced this wait.",
                }),
            ));
        }
        answers.extend(self.poll(public, now));
        answers
    }

    fn wait(
        &mut self,
        public: &PublicSnapshot,
        reply: R,
        session: &str,
        timeout_seconds: Option<u64>,
        now: Instant,
    ) -> Vec<Answer<R>> {
        if let Err(refusal) = self.check_session(session) {
            return vec![(reply, refusal)];
        }
        self.hold_talk_wait(
            public,
            TalkWait {
                reply,
                deadline: timeout_deadline(timeout_seconds, now),
                replied: None,
            },
            now,
        )
    }

    fn reply(
        &mut self,
        public: &PublicSnapshot,
        reply: R,
        args: ReplyArgs,
        now: Instant,
    ) -> Vec<Answer<R>> {
        if let Err(refusal) = self.check_session(&args.session) {
            return vec![(reply, refusal)];
        }
        let cleaned = match clean_message(&args.text) {
            Ok(cleaned) => cleaned,
            Err(error) => return vec![(reply, refused("invalid_message", error))],
        };
        if self
            .store
            .record()
            .answered_exchanges
            .contains(&args.exchange_id)
        {
            return vec![(
                reply,
                refused(
                    "duplicate_exchange",
                    format!("Exchange {} already received a reply.", args.exchange_id),
                ),
            )];
        }
        if self
            .store
            .record()
            .dismissed_exchanges
            .contains(&args.exchange_id)
        {
            return vec![(
                reply,
                refused(
                    "dismissed_exchange",
                    format!("Exchange {} was dismissed.", args.exchange_id),
                ),
            )];
        }
        let Some(pos) = self
            .store
            .record()
            .pending_exchanges
            .iter()
            .position(|ex| ex.exchange_id == args.exchange_id)
        else {
            return vec![(
                reply,
                refused(
                    "unknown_exchange",
                    format!("Exchange {} is not pending.", args.exchange_id),
                ),
            )];
        };
        let mut next = self.store.record().clone();
        next.pending_exchanges.remove(pos);
        next.answered_exchanges.push(args.exchange_id);
        let message_id = next.next_message_id;
        next.next_message_id += 1;
        let delivered_while_muted = next.muted;
        let club = next.manager.club;
        let name = next.manager.name.clone();
        let manager_message = ChatMessage {
            message_id,
            exchange_id: args.exchange_id,
            speaker: Speaker::Manager,
            club,
            name,
            text: cleaned,
            baseball_revision: public.public.revision,
            delivered_while_muted,
            remark_id: None,
        };
        next.transcript.push(manager_message);
        if let Err(error) = self.store.persist(next) {
            return vec![(reply, refused("persistence_failed", error))];
        }
        if let Some(active) = self.active.as_mut() {
            active.read_exchanges.remove(&args.exchange_id);
            active.told_exchanges.remove(&args.exchange_id);
        }
        let mut answers = self.poll_human_waits(now, false);

        let has_other_unread = !self.store.record().muted
            && self.active.as_ref().is_some_and(|active| {
                self.store
                    .record()
                    .pending_exchanges
                    .iter()
                    .any(|ex| !active.read_exchanges.contains(&ex.exchange_id))
            });
        if args.wait && !has_other_unread {
            let meta = RepliedMeta {
                kind: TalkMetaKind::Replied,
                exchange_id: args.exchange_id,
                message_id,
                delivered_while_muted,
            };
            answers.extend(self.hold_talk_wait(
                public,
                TalkWait {
                    reply,
                    deadline: timeout_deadline(args.timeout_seconds, now),
                    replied: Some(meta),
                },
                now,
            ));
            return answers;
        }

        let view = public_view(self.store.record(), public);
        answers.push((
            reply,
            json!({
                "status": "replied",
                "exchange_id": args.exchange_id,
                "message_id": message_id,
                "delivered_while_muted": delivered_while_muted,
                "view": view,
            }),
        ));
        answers
    }

    fn remark(
        &mut self,
        public: &PublicSnapshot,
        reply: R,
        args: RemarkArgs,
        now: Instant,
    ) -> Vec<Answer<R>> {
        if let Err(refusal) = self.check_session(&args.session) {
            return vec![(reply, refusal)];
        }
        let cleaned = match clean_message(&args.text) {
            Ok(cleaned) => cleaned,
            Err(error) => return vec![(reply, refused("invalid_message", error))],
        };
        let remark_key = match args.remark_id {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return vec![(
                        reply,
                        refused("invalid_request", "remark_id must not be empty."),
                    )];
                }
                if self
                    .store
                    .record()
                    .seen_remarks
                    .iter()
                    .any(|seen| seen == trimmed)
                {
                    return vec![(
                        reply,
                        refused(
                            "duplicate_remark",
                            format!("Remark '{trimmed}' was already delivered."),
                        ),
                    )];
                }
                Some(trimmed.to_owned())
            }
            None => None,
        };
        let mut next = self.store.record().clone();
        let message_id = next.next_message_id;
        let exchange_id = next.next_exchange_id;
        next.next_message_id += 1;
        next.next_exchange_id += 1;
        let delivered_while_muted = next.muted;
        let club = next.manager.club;
        let name = next.manager.name.clone();
        if let Some(key) = &remark_key {
            next.seen_remarks.push(key.clone());
        }
        next.transcript.push(ChatMessage {
            message_id,
            exchange_id,
            speaker: Speaker::Manager,
            club,
            name,
            text: cleaned,
            baseball_revision: public.public.revision,
            delivered_while_muted,
            remark_id: remark_key.clone(),
        });
        if let Err(error) = self.store.persist(next) {
            return vec![(reply, refused("persistence_failed", error))];
        }

        let has_unread = !self.store.record().muted
            && self.active.as_ref().is_some_and(|active| {
                self.store
                    .record()
                    .pending_exchanges
                    .iter()
                    .any(|ex| !active.read_exchanges.contains(&ex.exchange_id))
            });
        if args.wait && !has_unread {
            let meta = RepliedMeta {
                kind: TalkMetaKind::Remarked,
                exchange_id,
                message_id,
                delivered_while_muted,
            };
            return self.hold_talk_wait(
                public,
                TalkWait {
                    reply,
                    deadline: timeout_deadline(args.timeout_seconds, now),
                    replied: Some(meta),
                },
                now,
            );
        }

        let view = public_view(self.store.record(), public);
        let mut answer = json!({
            "status": "remarked",
            "exchange_id": exchange_id,
            "message_id": message_id,
            "delivered_while_muted": delivered_while_muted,
            "view": view,
        });
        if let Some(key) = remark_key {
            answer["remark_id"] = json!(key);
        }
        vec![(reply, answer)]
    }

    fn leave(&mut self, reply: R, session: &str) -> Vec<Answer<R>> {
        if let Err(refusal) = self.check_session(session) {
            return vec![(reply, refusal)];
        }
        let mut dropped_ids = BTreeSet::new();
        if let Some(active) = &self.active {
            dropped_ids.extend(active.told_exchanges.iter().copied());
            dropped_ids.extend(active.read_exchanges.iter().copied());
        }
        if !dropped_ids.is_empty() {
            self.mark_exchanges_uncertain(
                &dropped_ids,
                "The opposing manager talk session left before replying.",
            );
        }
        let mut answers: Vec<Answer<R>> = self
            .retire_active(false, "Talk session left.")
            .into_iter()
            .collect();
        answers.push((reply, json!({ "status": "left" })));
        answers
    }
}

fn normalize_companion_path(path: &Path) -> Result<PathBuf, String> {
    let abs = path::absolute(path).map_err(|error| format!("Invalid companion path: {error}"))?;
    let Some(name) = abs.file_name() else {
        return Err("Companion recovery requires a file path.".into());
    };
    let Some(parent) = abs.parent() else {
        return Ok(abs);
    };
    match parent.canonicalize() {
        Ok(resolved) => Ok(resolved.join(name)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(abs),
        Err(error) => Err(format!(
            "Could not resolve companion parent directory {}: {error}",
            parent.display()
        )),
    }
}

fn ensure_unused_companion_destination(original: &Path, destination: &Path) -> Result<(), String> {
    if destination.file_name().is_none() || lock_path(destination).parent() != destination.parent()
    {
        return Err("Companion recovery requires a destination file path.".into());
    }
    let orig_norm = normalize_companion_path(original)?;
    let dest_norm = normalize_companion_path(destination)?;
    let orig_prev = previous_path(&orig_norm);
    let dest_prev = previous_path(&dest_norm);
    let dest_lock = lock_path(&dest_norm);
    for candidate in [&dest_norm, &dest_prev, &dest_lock] {
        if *candidate == orig_norm || *candidate == orig_prev {
            return Err(
                "Recovery destination must be distinct from both source companion records.".into(),
            );
        }
    }
    match std::fs::symlink_metadata(destination) {
        Ok(_) => {
            return Err(
                "Recovery destination already has a manager conversation record; choose an unused --save path."
                    .into(),
            );
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Could not inspect recovery destination {}: {error}",
                destination.display()
            ));
        }
    }
    let raw_dest_prev = previous_path(destination);
    match std::fs::symlink_metadata(&raw_dest_prev) {
        Ok(_) => {
            return Err(
                "Recovery destination already has a previous manager conversation backup; choose an unused --save path."
                    .into(),
            );
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Could not inspect recovery destination backup {}: {error}",
                raw_dest_prev.display()
            ));
        }
    }
    let raw_dest_lock = lock_path(destination);
    match std::fs::symlink_metadata(&raw_dest_lock) {
        Ok(meta) if meta.is_symlink() => {
            return Err(
                "The recovery companion lock path is a symbolic link; choose another --save path."
                    .into(),
            );
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Could not inspect recovery companion lock {}: {error}",
                raw_dest_lock.display()
            ));
        }
    }
    Ok(())
}

fn load_recoverable_companion(
    original_companion: &Path,
    expected_series: Option<&str>,
) -> Result<ConversationRecord, String> {
    let active_error = match save::load(&CompanionFormat, original_companion) {
        Ok(Some((record, _))) => {
            if let Some(expected) = expected_series
                && record.series != expected
            {
                return Err("Manager conversation record belongs to a different series.".into());
            }
            return Ok(record);
        }
        Ok(None) => None,
        Err(error) => Some(error),
    };

    let previous = previous_path(original_companion);
    match save::load(&CompanionFormat, &previous) {
        Ok(Some((record, _))) => {
            if let Some(expected) = expected_series
                && record.series != expected
            {
                return Err("Manager conversation record belongs to a different series.".into());
            }
            Ok(record)
        }
        Ok(None) => match active_error {
            Some(error) => Err(format!(
                "Could not load manager conversation record. {error}"
            )),
            None => Err("No manager conversation record exists to recover.".into()),
        },
        Err(error) => Err(format!(
            "Could not recover manager conversation record from previous backup. {error}"
        )),
    }
}

fn trim_record_to_revision(
    record: &ConversationRecord,
    max_baseball_revision: u64,
) -> ConversationRecord {
    let transcript: Vec<ChatMessage> = record
        .transcript
        .iter()
        .filter(|msg| msg.baseball_revision <= max_baseball_revision)
        .cloned()
        .collect();
    let retained_human_prompts: Vec<&ChatMessage> = transcript
        .iter()
        .filter(|msg| msg.speaker == Speaker::Human)
        .collect();
    let retained_human_ids: BTreeSet<u64> = retained_human_prompts
        .iter()
        .map(|msg| msg.exchange_id)
        .collect();
    let retained_manager_reply_ids: BTreeSet<u64> = transcript
        .iter()
        .filter(|msg| msg.speaker == Speaker::Manager)
        .map(|msg| msg.exchange_id)
        .collect();

    let answered_exchanges: Vec<u64> = record
        .answered_exchanges
        .iter()
        .copied()
        .filter(|id| retained_manager_reply_ids.contains(id))
        .collect();
    let answered_set: BTreeSet<u64> = answered_exchanges.iter().copied().collect();

    let dismissed_exchanges: Vec<u64> = record
        .dismissed_exchanges
        .iter()
        .copied()
        .filter(|id| retained_human_ids.contains(id) && !answered_set.contains(id))
        .collect();
    let dismissed_set: BTreeSet<u64> = dismissed_exchanges.iter().copied().collect();

    let mut pending_exchanges: Vec<PendingExchange> = record
        .pending_exchanges
        .iter()
        .filter(|ex| {
            ex.baseball_revision <= max_baseball_revision
                && !answered_set.contains(&ex.exchange_id)
                && !dismissed_set.contains(&ex.exchange_id)
        })
        .cloned()
        .collect();
    let mut pending_set: BTreeSet<u64> =
        pending_exchanges.iter().map(|ex| ex.exchange_id).collect();

    // If a human prompt was committed <= max_baseball_revision but its manager reply was
    // dropped because it arrived at a later revision, keep it pending (Uncertain) so the
    // recovered transcript remains coherent.
    for prompt in retained_human_prompts {
        if !answered_set.contains(&prompt.exchange_id)
            && !dismissed_set.contains(&prompt.exchange_id)
            && pending_set.insert(prompt.exchange_id)
        {
            pending_exchanges.push(PendingExchange {
                exchange_id: prompt.exchange_id,
                prompt_message_id: prompt.message_id,
                baseball_revision: prompt.baseball_revision,
                text: prompt.text.clone(),
                delivery_state: DeliveryState::Uncertain,
                uncertain_reason: Some(
                    "Recovered before the manager's reply was committed; retry or dismiss.".into(),
                ),
            });
        }
    }

    let dropped_remark_ids: BTreeSet<&str> = record
        .transcript
        .iter()
        .filter(|msg| msg.baseball_revision > max_baseball_revision)
        .filter_map(|msg| msg.remark_id.as_deref())
        .collect();
    let seen_remarks: Vec<String> = record
        .seen_remarks
        .iter()
        .filter(|key| !dropped_remark_ids.contains(key.as_str()))
        .cloned()
        .collect();

    ConversationRecord {
        series: record.series.clone(),
        manager: record.manager.clone(),
        muted: record.muted,
        next_message_id: record.next_message_id,
        next_exchange_id: record.next_exchange_id,
        transcript,
        pending_exchanges,
        answered_exchanges,
        dismissed_exchanges,
        seen_remarks,
    }
}

fn timeout_deadline(timeout_seconds: Option<u64>, now: Instant) -> Option<Instant> {
    timeout_seconds.and_then(|secs| now.checked_add(Duration::from_secs(secs)))
}

fn human_replied_answer(exchange_id: u64, manager_reply: &ChatMessage) -> Value {
    json!({
        "status": "replied",
        "exchange_id": exchange_id,
        "reply": manager_reply,
    })
}

fn attach_replied_meta(answer: &mut Value, replied: Option<RepliedMeta>) {
    if let Some(meta) = replied {
        let field = match meta.kind {
            TalkMetaKind::Replied => "replied",
            TalkMetaKind::Remarked => "remarked",
        };
        answer[field] = json!({
            "exchange_id": meta.exchange_id,
            "message_id": meta.message_id,
            "delivered_while_muted": meta.delivered_while_muted,
        });
    }
}

fn public_view<'a>(
    record: &'a ConversationRecord,
    public: &'a PublicSnapshot,
) -> PublicTalkView<'a> {
    let recent = record.transcript.len().saturating_sub(RECENT_TALK);
    let transcript: Vec<&ChatMessage> = record
        .transcript
        .iter()
        .enumerate()
        .filter(|(index, message)| {
            *index >= recent
                || record
                    .pending_exchanges
                    .iter()
                    .any(|pending| pending.exchange_id == message.exchange_id)
        })
        .map(|(_, message)| message)
        .collect();
    PublicTalkView {
        manager: &record.manager,
        game: public,
        conversation: ConversationView {
            muted: record.muted,
            earlier_messages: record.transcript.len() - transcript.len(),
            transcript,
            pending_exchanges: &record.pending_exchanges,
        },
    }
}

fn clean_message(text: &str) -> Result<String, String> {
    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Err("Say something: the message is empty.".into());
    }
    let count = cleaned.chars().count();
    if count > LONGEST_MESSAGE {
        return Err(format!(
            "A message holds at most {LONGEST_MESSAGE} characters; this one has {count}."
        ));
    }
    Ok(cleaned)
}

fn fresh_token() -> String {
    let hi = getrandom::u64().expect("OS entropy available for talk session token");
    let lo = getrandom::u64().expect("OS entropy available for talk session token");
    format!("talk-{hi:016x}{lo:016x}")
}

fn refused(reason: &'static str, error: impl Into<String>) -> Value {
    json!({
        "status": "refused",
        "ok": false,
        "reason": reason,
        "error": error.into(),
    })
}
