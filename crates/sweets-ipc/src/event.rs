use serde::{Deserialize, Serialize};

use crate::{InputId, LayerId, OutputId, WindowId, WorkspaceId};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub filters: Vec<EventFilter>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventFilter {
    Focus,
    Window,
    WindowMetadata,
    Scratchpad,
    Capture,
    Layer,
    Workspace,
    Output,
    Input,
    /// Opt-in physical device changes, excluding input contents.
    InputActivity,
    Keyboard,
    Status,
    Config,
    Lock,
    Shutdown,
}

impl EventFilter {
    pub const ALL: [Self; 15] = [
        Self::Focus,
        Self::Window,
        Self::WindowMetadata,
        Self::Scratchpad,
        Self::Capture,
        Self::Layer,
        Self::Workspace,
        Self::Output,
        Self::Input,
        Self::InputActivity,
        Self::Keyboard,
        Self::Status,
        Self::Config,
        Self::Lock,
        Self::Shutdown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Window => "window",
            Self::WindowMetadata => "window_metadata",
            Self::Scratchpad => "scratchpad",
            Self::Capture => "capture",
            Self::Layer => "layer",
            Self::Workspace => "workspace",
            Self::Output => "output",
            Self::Input => "input",
            Self::InputActivity => "input_activity",
            Self::Keyboard => "keyboard",
            Self::Status => "status",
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

/// requests retained events strictly newer than `after` for the selected filters.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventReplayQuery {
    pub after: u64,
    pub filters: Vec<EventFilter>,
}

/// a bounded event-stream slice ending at `sequence`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventReplay {
    pub after: u64,
    pub sequence: u64,
    pub filters: Vec<EventFilter>,
    pub events: Vec<Event>,
}

/// establishes a live stream at one synchronized replay boundary.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventResumeAck {
    pub after: u64,
    pub sequence: u64,
    pub filters: Vec<EventFilter>,
    pub status: EventResumeStatus,
    pub events: Vec<Event>,
}

/// reports whether an atomic resume could cover the requested cursor.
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
    Window(WindowEvent),
    WindowMetadata(WindowMetadataEvent),
    /// refetch scratchpad inspection; logical registry state changed
    Scratchpad,
    /// refetch the list of live captures
    Capture,
    Layer(LayerEvent),
    Workspace(WorkspaceEvent),
    Output(OutputEvent),
    Input(InputEvent),
    /// refetch input_activity; null means the previous device was removed
    InputActivity(crate::InputActivitySnapshot),
    /// the seat's keyboard snapshot changed, refetch keyboard query
    Keyboard,
    /// runtime modes or effective shortcut inhibition changed, refetch status query
    Status,
    Config(ConfigEvent),
    Lock(LockEvent),
    Shutdown,
}

impl EventKind {
    pub fn filter(&self) -> EventFilter {
        match self {
            Self::Focus(_) => EventFilter::Focus,
            Self::Window(_) => EventFilter::Window,
            Self::WindowMetadata(_) => EventFilter::WindowMetadata,
            Self::Scratchpad => EventFilter::Scratchpad,
            Self::Capture => EventFilter::Capture,
            Self::Layer(_) => EventFilter::Layer,
            Self::Workspace(_) => EventFilter::Workspace,
            Self::Output(_) => EventFilter::Output,
            Self::Input(_) => EventFilter::Input,
            Self::InputActivity(_) => EventFilter::InputActivity,
            Self::Keyboard => EventFilter::Keyboard,
            Self::Status => EventFilter::Status,
            Self::Config(_) => EventFilter::Config,
            Self::Lock(_) => EventFilter::Lock,
            Self::Shutdown => EventFilter::Shutdown,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FocusEvent {
    pub focused: Option<WindowId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowEvent {
    pub windows: Vec<WindowId>,
}

/// mapped windows whose descriptive metadata changed since the last observation
///
/// windows that appeared or disappeared are reported by [`WindowEvent`] instead,
/// so this payload only ever names windows that were already observed
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowMetadataEvent {
    pub windows: Vec<WindowId>,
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

/// refetch `layers` for these added, changed or removed live-root IDs
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerEvent {
    pub layers: Vec<LayerId>,
}
