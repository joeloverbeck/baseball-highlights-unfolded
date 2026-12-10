//! Provisional opposing-manager authority and public conversation boundary (#265).
//!
//! This module is a bounded, removable entry probe (`WORK-2`, `EVID-4`): deleting
//! `src/manager/` and its tabletop host removes it cleanly without touching the
//! incumbent two-seat entry or `SeriesFormat` replay saves.

mod choice;
pub mod cli;
mod folders;
mod talk;
mod view;

pub use choice::{Answer, ChoiceHost, Table};
pub use folders::{CHOICE_CLIENT, ManagerFolders, TALK_CLIENT};
pub use talk::{
    ChatMessage, CompanionStore, ConversationRecord, ConversationView, DeliveryState,
    ExchangeActionError, LONGEST_MESSAGE, ManagerBinding, PendingExchange, PublicTalkView,
    RECENT_TALK, Speaker, TalkHost, companion_path, provider_display_label,
};
pub use view::{
    ChoiceRoster, ChoiceView, LegalOption, NamedCard, PublicRoster, PublicSnapshot, PublicTable,
    TalkRoster,
};
