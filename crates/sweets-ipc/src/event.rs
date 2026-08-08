use serde::{Deserialize, Serialize};

use crate::{InputId, OutputId, ViewId, WorkspaceId};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub filters: Vec<EventFilter>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventFilter {
    Focus,
    View,
    Workspace,
    Output,
    Input,
    Config,
    Lock,
    Shutdown,
}

impl EventFilter {
    pub const ALL: [Self; 8] = [
        Self::Focus,
        Self::View,
        Self::Workspace,
        Self::Output,
        Self::Input,
        Self::Config,
        Self::Lock,
        Self::Shutdown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::View => "view",
            Self::Workspace => "workspace",
            Self::Output => "output",
            Self::Input => "input",
            Self::Config => "config",
            Self::Lock => "lock",
            Self::Shutdown => "shutdown",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionAck {
    pub filters: Vec<EventFilter>,
    pub sequence: u64,
}

/// Requests retained events strictly newer than `after` for the selected filters.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventReplayQuery {
    pub after: u64,
    pub filters: Vec<EventFilter>,
}

/// A bounded event-stream slice ending at `sequence`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventReplay {
    pub after: u64,
    pub sequence: u64,
    pub filters: Vec<EventFilter>,
    pub events: Vec<Event>,
}

/// Establishes a live stream at one synchronized replay boundary.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventResumeAck {
    pub after: u64,
    pub sequence: u64,
    pub filters: Vec<EventFilter>,
    pub status: EventResumeStatus,
    pub events: Vec<Event>,
}

/// Reports whether an atomic resume could cover the requested cursor.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventResumeStatus {
    Replayed,
    TooOld,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub version: u16,
    pub sequence: u64,
    pub event: EventKind,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum EventKind {
    Focus(FocusEvent),
    View(ViewEvent),
    Workspace(WorkspaceEvent),
    Output(OutputEvent),
    Input(InputEvent),
    Config(ConfigEvent),
    Lock(LockEvent),
    Shutdown,
}

impl EventKind {
    pub fn filter(&self) -> EventFilter {
        match self {
            Self::Focus(_) => EventFilter::Focus,
            Self::View(_) => EventFilter::View,
            Self::Workspace(_) => EventFilter::Workspace,
            Self::Output(_) => EventFilter::Output,
            Self::Input(_) => EventFilter::Input,
            Self::Config(_) => EventFilter::Config,
            Self::Lock(_) => EventFilter::Lock,
            Self::Shutdown => EventFilter::Shutdown,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FocusEvent {
    pub focused: Option<ViewId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViewEvent {
    pub views: Vec<ViewId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceEvent {
    pub active: Vec<WorkspaceId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutputEvent {
    pub outputs: Vec<OutputId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputEvent {
    pub inputs: Vec<InputId>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigEvent {
    pub generation: u64,
    pub reload_pending: bool,
    pub failed: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LockEvent {
    pub active: bool,
}
