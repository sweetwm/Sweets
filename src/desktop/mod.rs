use std::collections::HashMap;
use sweets_config::SpecialName;

use crate::layout::{
    LayoutBorder, LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, LayoutStyleOverrides,
    MasterCount, MasterPosition, MasterRatio, SlideTie,
};

mod arrange;
mod border;
mod cascade;
mod dialog;
mod floating;
mod fullscreen;
mod gaps;
mod groups;
pub(crate) use groups::{
    GroupId, GroupMembership, OpeningGroup, TabBar, TabDrop, TabDropSide, TabSelection,
};
mod layout_config;
mod lifecycle;
mod master;
mod master_area;
#[cfg(test)]
mod master_area_tests;
mod navigation;
mod opening;
mod order;
mod output;
pub(crate) mod overview;
mod pin;
pub(crate) use pin::PinOutcome;
mod placement;
mod presentation;
mod recency;
mod remembered_geometry;
mod reset;
mod resize;
mod scratchpad;
mod scrolling;
mod slots;
mod snap;
mod spawn_origin;
mod special;
pub(crate) use scratchpad::{
    ScratchpadId, ScratchpadRequestOutcome, ScratchpadSnapshot, ScratchpadStartup,
};
mod stacking;
mod style;
#[cfg(test)]
mod style_tests;
mod workspace;
pub(crate) use workspace::{WorkspaceMoveError, WorkspaceMoveTarget, WorkspacePreview};

pub(crate) use floating::{AspectRatio, FloatingMove, FloatingPresetError, GrabKind, ResizeEdge};
pub(crate) use layout_config::WorkspaceLayoutUpdate;
pub(crate) use navigation::{CycleDirection, Direction, DirectionalMoveRefusal};
pub(crate) use opening::WorkspaceFloatingDefaults;
pub(crate) use output::{
    OutputMoveWorkspace, OutputPlacement, OutputPlacementError, OutputPlacementInput,
    resolve_output_placements,
};
pub(crate) use placement::{MoveDropIntent, MovePoint, TiledMove, TiledMoveAnchor};
pub(crate) use remembered_geometry::ClosingGeometry;
pub(crate) use reset::LayoutResetScope;
pub(crate) use resize::{ResizeAxis, ResizeDirection, TiledResize};
pub(crate) use scrolling::{
    ColumnCenter, ColumnMove, ColumnOutputMove, ColumnSide, ColumnSizing, RevealIntent,
    ScrollingPosition, StripGesture,
};
pub(crate) use spawn_origin::OriginPlacement;
pub(crate) use special::SpecialSelection;
pub(crate) use stacking::{FloatingStackDirection, FloatingStackRefusal};
pub(crate) use style::{OutputOverrides, WorkspaceOverrides};

const WORKSPACE_COUNT: u8 = sweets_config::WORKSPACE_COUNT_MAX;
const DEFAULT_WORKSPACE: WorkspaceId = WorkspaceId::shared(1);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct ViewId(u64);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct WorkspaceId {
    number: u8,
    output: Option<OutputId>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum WorkspaceRef {
    Numbered(WorkspaceId),
    Special(SpecialId),
    Scratchpad(ScratchpadId),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SpecialId(u16);

/// one named special workspace and the desktop state it owns
#[derive(Clone)]
struct SpecialWorkspace {
    id: SpecialId,
    name: SpecialName,
    workspace: WorkspaceRecord,
    remembered_family: Option<ViewId>,
    selected_members: Vec<ViewId>,
}

/// special workspace currently shown and the output hosting it
#[derive(Clone, Copy)]
struct VisibleSpecial {
    id: SpecialId,
    output: OutputId,
    selected_root: Option<ViewId>,
}

impl ViewId {
    pub(crate) fn number(self) -> u64 {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn for_test(number: u64) -> Self {
        Self(number)
    }
}

impl WorkspaceId {
    pub(crate) fn from_number(number: u8) -> Option<Self> {
        (1..=WORKSPACE_COUNT)
            .contains(&number)
            .then_some(Self::shared(number))
    }

    pub(crate) fn number(self) -> u8 {
        self.number
    }

    const fn shared(number: u8) -> Self {
        Self {
            number,
            output: None,
        }
    }

    const fn for_output(number: u8, output: OutputId) -> Self {
        Self {
            number,
            output: Some(output),
        }
    }

    fn output(self) -> Option<OutputId> {
        self.output
    }
}

impl WorkspaceRef {
    pub(crate) fn numbered(self) -> Option<WorkspaceId> {
        match self {
            Self::Numbered(workspace) => Some(workspace),
            Self::Special(_) | Self::Scratchpad(_) => None,
        }
    }

    pub(crate) fn is_scratchpad(self) -> bool {
        matches!(self, Self::Scratchpad(_))
    }

    pub(crate) fn is_special(self) -> bool {
        matches!(self, Self::Special(_))
    }

    fn special(self) -> Option<SpecialId> {
        match self {
            Self::Special(id) => Some(id),
            Self::Numbered(_) | Self::Scratchpad(_) => None,
        }
    }
}

impl From<WorkspaceId> for WorkspaceRef {
    fn from(workspace: WorkspaceId) -> Self {
        Self::Numbered(workspace)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct OutputId(u64);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct OutputIdentity(String);

impl OutputIdentity {
    pub(crate) fn new(connector: &str, make: &str, model: &str, serial_number: &str) -> Self {
        Self(format!(
            "{connector}\u{1f}{make}\u{1f}{model}\u{1f}{serial_number}"
        ))
    }
}

pub(crate) struct OutputDescriptor {
    identity: OutputIdentity,
    name: String,
    bounds: LayoutRect,
    monitor_identity: MonitorOutputIdentity,
}

/// EDID identity supplied by the backend, separate from Smithay's output label
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct MonitorOutputIdentity {
    pub(crate) connector: String,
    pub(crate) make: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) serial: Option<String>,
}

impl MonitorOutputIdentity {
    fn borrowed(&self) -> sweets_config::MonitorIdentity<'_> {
        sweets_config::MonitorIdentity {
            connector: &self.connector,
            make: self.make.as_deref(),
            model: self.model.as_deref(),
            serial: self.serial.as_deref(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorkspaceSnapshot {
    pub(crate) id: WorkspaceId,
    pub(crate) protocol_id: String,
    pub(crate) output_name: Option<String>,
    pub(crate) active: bool,
    pub(crate) open_as_floating: bool,
    pub(crate) name: String,
    pub(crate) urgent: bool,
    pub(crate) layout: LayoutKind,
    pub(crate) master_position: MasterPosition,
    pub(crate) windows: Vec<ViewId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceSnapshotError {
    Ambiguous,
    OutputNotFound,
}

impl OutputDescriptor {
    pub(crate) fn new(identity: OutputIdentity, name: String, bounds: LayoutRect) -> Self {
        Self {
            identity,
            monitor_identity: MonitorOutputIdentity {
                connector: name.clone(),
                ..MonitorOutputIdentity::default()
            },
            name,
            bounds,
        }
    }

    pub(crate) fn with_monitor_identity(mut self, identity: MonitorOutputIdentity) -> Self {
        self.monitor_identity = identity;
        self
    }

    pub(crate) fn bounds(&self) -> LayoutRect {
        self.bounds
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    #[cfg(test)]
    pub(crate) fn test(name: &str, bounds: LayoutRect) -> Self {
        Self::new(
            OutputIdentity::new(name, "test", "test", name),
            name.to_owned(),
            bounds,
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewLifecycle {
    Unmapped,
    Mapped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewMode {
    Tiled,
    Floating,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewPresentation {
    Normal,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum StackingClass {
    Below,
    #[default]
    Normal,
    Above,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct WindowSizeHints {
    pub(crate) minimum: Option<(i32, i32)>,
    pub(crate) maximum: Option<(i32, i32)>,
    pub(crate) aspect: Option<((i32, i32), (i32, i32))>,
}

/// content size bounds an immutable opening rule placed on one view
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RuleSizeBounds {
    pub(crate) minimum: Option<sweets_config::RuleSize>,
    pub(crate) maximum: Option<sweets_config::RuleSize>,
}

impl RuleSizeBounds {
    fn is_empty(self) -> bool {
        self.minimum.is_none() && self.maximum.is_none()
    }

    /// overlays these bounds onto the clients own hints for one work area
    fn overlay(self, hints: WindowSizeHints, bounds: Option<LayoutRect>) -> WindowSizeHints {
        if self.is_empty() {
            return hints;
        }
        let Some(area) = bounds else {
            return hints;
        };
        WindowSizeHints {
            minimum: self
                .minimum
                .map(|size| resolve_rule_size(size, area))
                .or(hints.minimum),
            maximum: self
                .maximum
                .map(|size| resolve_rule_size(size, area))
                .or(hints.maximum),
            aspect: hints.aspect,
        }
    }
}

fn resolve_rule_size(size: sweets_config::RuleSize, bounds: LayoutRect) -> (i32, i32) {
    (
        floating::geometry::resolve_length(size.width(), bounds.size.0),
        floating::geometry::resolve_length(size.height(), bounds.size.1),
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SizeHintFloatingReason {
    FixedAxis,
    MaximumBelowTile,
}

impl WindowSizeHints {
    pub(crate) fn has_fixed_axis(self) -> bool {
        self.minimum.zip(self.maximum).is_some_and(|(min, max)| {
            (min.0 > 0 && min.0 == max.0) || (min.1 > 0 && min.1 == max.1)
        })
    }

    pub(crate) fn floating_reason(
        self,
        prospective_tile: Option<(i32, i32)>,
    ) -> Option<SizeHintFloatingReason> {
        if self.has_fixed_axis() {
            return Some(SizeHintFloatingReason::FixedAxis);
        }
        let target = prospective_tile?;
        self.maximum
            .is_some_and(|maximum| {
                (maximum.0 > 0 && maximum.0 < target.0) || (maximum.1 > 0 && maximum.1 < target.1)
            })
            .then_some(SizeHintFloatingReason::MaximumBelowTile)
    }

    pub(crate) fn constrain(self, requested: (i32, i32)) -> (i32, i32) {
        let mut size = (requested.0.max(1), requested.1.max(1));
        if let Some(minimum) = self.minimum {
            size.0 = size.0.max(minimum.0.max(1));
            size.1 = size.1.max(minimum.1.max(1));
        }
        if let Some(maximum) = self.maximum {
            if maximum.0 > 0 {
                size.0 = size.0.min(maximum.0);
            }
            if maximum.1 > 0 {
                size.1 = size.1.min(maximum.1);
            }
        }
        constrain_aspect(size, self.aspect)
    }
}

fn constrain_aspect(mut size: (i32, i32), aspect: Option<((i32, i32), (i32, i32))>) -> (i32, i32) {
    let Some((minimum, maximum)) = aspect else {
        return size;
    };
    if minimum.0 > 0
        && minimum.1 > 0
        && i64::from(size.0) * i64::from(minimum.1) < i64::from(size.1) * i64::from(minimum.0)
    {
        size.0 = (i64::from(size.1) * i64::from(minimum.0) / i64::from(minimum.1))
            .clamp(1, i64::from(i32::MAX)) as i32;
    }
    if maximum.0 > 0
        && maximum.1 > 0
        && i64::from(size.0) * i64::from(maximum.1) > i64::from(size.1) * i64::from(maximum.0)
    {
        size.1 = (i64::from(size.0) * i64::from(maximum.1) / i64::from(maximum.0))
            .clamp(1, i64::from(i32::MAX)) as i32;
    }
    size
}

#[derive(Clone)]
struct ViewRecord {
    id: ViewId,
    parent: Option<ViewId>,
    keyboard_layout: u32,
    workspace: WorkspaceRef,
    lifecycle: ViewLifecycle,
    closing: Option<lifecycle::CloseReflow>,
    mode: ViewMode,
    presentation: ViewPresentation,
    minimized: bool,
    target: Option<LayoutRect>,
    /// Derived with target by the slot allocator, bounded by the actual slot.
    tab_reservation: groups::TabReservation,
    floating_geometry: Option<LayoutRect>,
    stack_weight: u32,
    grid_weight: u32,
    urgent: Option<UrgencyMark>,
    focus_mark: Option<recency::FocusMark>,
    floating_raise: u64,
    borderless: bool,
    rule_border_width: Option<u16>,
    size_hints: WindowSizeHints,
    rule_size_bounds: RuleSizeBounds,
    keep_aspect_ratio: bool,
    stacking: StackingClass,
    stacking_override: Option<StackingClass>,
    auto_focus_on_map: bool,
    /// the pin anchor is retained while fullscreen or maximized
    pin: Option<OutputId>,
    slot_memories: Vec<SlotMemory>,
    group: Option<GroupId>,
    opening_group: Option<groups::OpeningGroup>,
    column: Option<scrolling::ColumnId>,
    column_width: scrolling::ColumnWidthState,
    column_weight: u32,
}

/// order in which a view was marked urgent
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct UrgencyMark(u64);

/// tiled slot a view occupied in one workspace it was moved out of
#[derive(Clone, Copy)]
struct SlotMemory {
    workspace: WorkspaceRef,
    after: Option<ViewId>,
    group: Option<GroupId>,
}

#[derive(Clone)]
struct WorkspaceRecord {
    id: WorkspaceRef,
    tiled_order: Vec<ViewId>,
    floating_stack: Vec<ViewId>,
    focused: Option<ViewId>,
    layout: LayoutKind,
    layout_overridden: bool,
    open_as_floating_override: Option<bool>,
    master_ratio: MasterRatio,
    master_ratio_overridden: bool,
    master_count: MasterCount,
    master_count_overridden: bool,
    master_position: MasterPosition,
    master_position_overridden: bool,
    runtime_gaps: Option<RuntimeGaps>,
    dwindle_ratios: Vec<MasterRatio>,
    grid_row_weights: Vec<u32>,
    strip_direction: sweets_config::StripDirection,
    strip_direction_overridden: bool,
    home_output: Option<OutputId>,
    last_bounds: Option<LayoutRect>,
    last_full_bounds: Option<LayoutRect>,
    scroll_camera: Option<scrolling::ScrollCamera>,
}

impl WorkspaceRecord {
    fn new(
        id: WorkspaceRef,
        layout: LayoutKind,
        master_ratio: MasterRatio,
        master_count: MasterCount,
        master_position: MasterPosition,
        strip_direction: sweets_config::StripDirection,
    ) -> Self {
        Self {
            id,
            tiled_order: Vec::new(),
            floating_stack: Vec::new(),
            focused: None,
            layout,
            layout_overridden: false,
            open_as_floating_override: None,
            master_ratio,
            master_ratio_overridden: false,
            master_count,
            master_count_overridden: false,
            master_position,
            master_position_overridden: false,
            runtime_gaps: None,
            dwindle_ratios: Vec::new(),
            grid_row_weights: Vec::new(),
            strip_direction,
            strip_direction_overridden: false,
            home_output: None,
            last_bounds: None,
            last_full_bounds: None,
            scroll_camera: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RuntimeGaps {
    Visible(LayoutGaps),
    Hidden(Option<LayoutGaps>),
}

#[derive(Clone)]
struct OutputRecord {
    id: OutputId,
    identity: OutputIdentity,
    name: String,
    monitor_identity: MonitorOutputIdentity,
    bounds: LayoutRect,
    work_area_source: LayoutRect,
    work_area: LayoutRect,
    workspace: Option<WorkspaceId>,
    previous_workspace: Option<WorkspaceId>,
}

#[derive(Clone)]
struct OutputMemory {
    id: OutputId,
    identity: OutputIdentity,
    name: String,
    workspace: Option<WorkspaceId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct WorkspacePin {
    workspace: WorkspaceId,
    monitors: Vec<sweets_config::MonitorSelector>,
}

/// how a mapped view's membership bears on XDG suspension
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum XdgMembership {
    Shown,
    /// its workspace is on no output, though Overview may still draw it
    OffOutput,
    /// minimized, an inactive tab or outside the shown special family, so never visible
    Excluded,
}

#[derive(Clone)]
pub(crate) struct DesktopState {
    views: Vec<ViewRecord>,
    workspaces: Vec<WorkspaceRecord>,
    specials: Vec<SpecialWorkspace>,
    scratchpads: Vec<scratchpad::Scratchpad>,
    focused_scratchpad: Option<ScratchpadId>,
    next_scratchpad_id: u64,
    next_scratchpad_launch: u64,
    configured_names: Vec<SpecialName>,
    next_special_id: u16,
    workspace_count: u8,
    workspace_mode: sweets_config::WorkspaceMode,
    default_layout: LayoutKind,
    default_master_ratio: MasterRatio,
    default_master_count: MasterCount,
    center_when_single_stack: bool,
    default_master_position: sweets_config::MasterPosition,
    new_window: sweets_config::NewWindowPlacement,
    reorder_ratio: sweets_config::ReorderRatio,
    floating_placement: sweets_config::FloatingPlacement,
    floating_step: u16,
    gaps_step: u16,
    layout_cycle: Vec<LayoutKind>,
    outputs: Vec<OutputRecord>,
    output_memory: Vec<OutputMemory>,
    workspace_pins: Vec<WorkspacePin>,
    gaps: LayoutGaps,
    struts: LayoutEdges,
    border: LayoutBorder,
    layout_styles: LayoutStyleOverrides,
    maximize_mode: sweets_config::MaximizeMode,
    output_overrides: style::OutputOverrides,
    workspace_overrides: style::WorkspaceOverrides,
    selected_output: Option<OutputId>,
    overview_open: bool,
    /// consumed by the first selection, so a later hotplug never re-applies it
    startup_focus_output: Option<String>,
    visible_special: Option<VisibleSpecial>,
    hide_special_on_workspace_change: bool,
    minimized_order: Vec<ViewId>,
    tiled_move_visual: Option<placement::TiledMoveVisual>,
    move_overlay: Option<placement::MoveOverlay>,
    snap: sweets_config::SnapConfig,
    scrolling: sweets_config::ScrollingConfig,
    next_column_id: u64,
    next_group_id: u64,
    locked_groups: std::collections::HashSet<GroupId>,
    group_tab_bars: std::collections::HashMap<GroupId, bool>,
    tabs: sweets_config::TabsConfig,
    floating_snap: Option<snap::FloatingSnap>,
    next_view_id: u64,
    next_output_id: u64,
    next_urgency_mark: u64,
    next_focus_mark: u64,
    next_floating_raise: u64,
    /// focus whose debounce has not resolved yet
    pending_focus: Option<recency::PendingFocus>,
    focus_debounce: std::time::Duration,
    focus_direction_only_overlap: bool,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self::new(
            LayoutKind::default(),
            MasterRatio::default(),
            sweets_config::MasterPosition::default(),
            LayoutGaps::default(),
            LayoutBorder::default(),
            sweets_config::WorkspaceMode::default(),
        )
    }
}

impl DesktopState {
    pub(crate) fn new(
        layout: LayoutKind,
        master_ratio: MasterRatio,
        master_position: sweets_config::MasterPosition,
        gaps: LayoutGaps,
        border: LayoutBorder,
        workspace_mode: sweets_config::WorkspaceMode,
    ) -> Self {
        Self {
            views: Vec::new(),
            workspaces: if workspace_mode == sweets_config::WorkspaceMode::Shared {
                (1..=WORKSPACE_COUNT)
                    .map(|number| {
                        WorkspaceRecord::new(
                            WorkspaceId::shared(number).into(),
                            layout,
                            master_ratio,
                            MasterCount::ONE,
                            MasterPosition::resolve(master_position, false),
                            sweets_config::StripDirection::default(),
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            },
            specials: Vec::new(),
            scratchpads: Vec::new(),
            focused_scratchpad: None,
            next_scratchpad_id: 1,
            next_scratchpad_launch: 0,
            configured_names: Vec::new(),
            next_special_id: 1,
            workspace_count: WORKSPACE_COUNT,
            workspace_mode,
            default_layout: layout,
            default_master_ratio: master_ratio,
            default_master_count: MasterCount::ONE,
            center_when_single_stack: false,
            default_master_position: master_position,
            new_window: sweets_config::NewWindowPlacement::default(),
            reorder_ratio: sweets_config::ReorderRatio::default(),
            floating_placement: sweets_config::FloatingPlacement::default(),
            floating_step: sweets_config::LayoutConfig::default().floating_step(),
            gaps_step: sweets_config::LayoutConfig::default().gaps_step(),
            snap: sweets_config::SnapConfig::default(),
            scrolling: sweets_config::ScrollingConfig::default(),
            next_column_id: 1,
            next_group_id: 1,
            locked_groups: Default::default(),
            group_tab_bars: Default::default(),
            tabs: sweets_config::TabsConfig::default(),
            floating_snap: None,
            layout_cycle: LayoutKind::ALL.to_vec(),
            outputs: Vec::new(),
            output_memory: Vec::new(),
            workspace_pins: Vec::new(),
            gaps,
            struts: LayoutEdges::default(),
            border,
            layout_styles: LayoutStyleOverrides::default(),
            maximize_mode: sweets_config::MaximizeMode::default(),
            output_overrides: style::OutputOverrides::default(),
            workspace_overrides: style::WorkspaceOverrides::default(),
            selected_output: None,
            overview_open: false,
            startup_focus_output: None,
            visible_special: None,
            hide_special_on_workspace_change: sweets_config::SpecialConfig::default()
                .hide_on_workspace_change(),
            minimized_order: Vec::new(),
            tiled_move_visual: None,
            move_overlay: None,
            next_view_id: 1,
            next_output_id: 1,
            next_urgency_mark: 1,
            next_focus_mark: 1,
            next_floating_raise: 1,
            pending_focus: None,
            focus_debounce: std::time::Duration::ZERO,
            focus_direction_only_overlap: sweets_config::GeneralConfig::default()
                .focus_direction_only_overlap(),
        }
    }

    pub(crate) fn replace_new_window(
        &mut self,
        placement: sweets_config::NewWindowPlacement,
    ) -> bool {
        if self.new_window == placement {
            return false;
        }
        self.new_window = placement;
        true
    }

    pub(crate) fn replace_reorder_ratio(&mut self, ratio: sweets_config::ReorderRatio) -> bool {
        if self.reorder_ratio == ratio {
            return false;
        }
        self.reorder_ratio = ratio;
        true
    }

    pub(crate) fn effective_size_hints(&self, id: ViewId) -> WindowSizeHints {
        let Some(view) = self.view(id) else {
            return WindowSizeHints::default();
        };
        view.rule_size_bounds
            .overlay(view.size_hints, self.bounds_for_view(id))
    }

    pub(crate) fn set_rule_size_bounds(&mut self, id: ViewId, bounds: RuleSizeBounds) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.rule_size_bounds == bounds {
            return false;
        }
        view.rule_size_bounds = bounds;
        true
    }

    /// names the output that should hold the initial selection
    pub(crate) fn replace_startup_focus_output(&mut self, output: Option<String>) {
        if self.selected_output.is_none() {
            self.startup_focus_output = output;
        }
    }

    pub(crate) fn replace_snap(&mut self, snap: sweets_config::SnapConfig) -> bool {
        if self.snap == snap {
            return false;
        }
        // an active grab keeps the policy it sampled at its start
        self.snap = snap;
        true
    }

    pub(crate) fn replace_floating_step(&mut self, step: u16) -> bool {
        if self.floating_step == step {
            return false;
        }
        self.floating_step = step;
        true
    }

    pub(crate) fn replace_layout_cycle(&mut self, cycle: &[LayoutKind]) -> bool {
        if cycle.is_empty() || self.layout_cycle == cycle {
            return false;
        }
        self.layout_cycle = cycle.to_vec();
        true
    }

    pub(crate) fn set_workspace_rules(&mut self, rules: &[sweets_config::WorkspaceRule]) {
        self.workspace_pins = output::workspace_pins(rules);
    }

    pub(crate) fn focus(&mut self, id: ViewId) -> bool {
        let Some(view) = self.views.iter().find(|view| {
            view.id == id
                && view.lifecycle == ViewLifecycle::Mapped
                && view.closing.is_none()
                && !view.minimized
                && self.special_allows_view(view.id)
                && self.special_parent_is_shown(view.id)
        }) else {
            return false;
        };
        let workspace = view.workspace;
        if self.scratchpad_cover_obscuring(id).is_some() {
            return false;
        }
        if let Some(cover) = self
            .cover_for_workspace(workspace)
            .filter(|cover| *cover != id && !self.scratchpad_descendant_of(id, *cover))
        {
            tracing::debug!(
                ?id,
                ?cover,
                "focus refused: another window covers the workspace"
            );
            return false;
        }
        let Some(output) = self.output_id_for_workspace(workspace) else {
            return false;
        };
        let previous = self.focused();
        let previous_output = self.selected_output;
        self.set_selected_output(Some(output));
        self.remember_focus(workspace, id);
        self.raise_floating(workspace, id);
        self.retile_workspace(workspace);
        previous != Some(id) || previous_output != Some(output)
    }

    pub(crate) fn target(&self, id: ViewId) -> Option<LayoutRect> {
        if let Some(visual) = self.tiled_move_visual.filter(|visual| visual.view_id == id) {
            return Some(visual.target);
        }
        self.view(id).and_then(|view| view.target)
    }

    pub(crate) fn initial_target(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.view(id)?;
        if view.presentation == ViewPresentation::Fullscreen {
            return self.full_bounds_for_workspace(view.workspace);
        }
        if view.presentation == ViewPresentation::Maximized {
            return self.maximized_target(view.workspace);
        }
        let bounds = self.bounds_for_workspace(view.workspace)?;
        if view.mode == ViewMode::Floating {
            return view
                .floating_geometry
                .or_else(|| Some(floating::initial_geometry(bounds)));
        }
        self.opening_group_target(id)
            .or_else(|| self.initial_tiled_target(id))
    }

    fn initial_tiled_target(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.view(id)?;
        let bounds = self.bounds_for_workspace(view.workspace)?;
        let projection = self.tiled_projection(view.workspace);
        let mapped_count = projection.len();
        let workspace = self.workspace(view.workspace)?;
        let slot = if workspace.layout == LayoutKind::Scrolling {
            self.scrolling_initial_target(view.workspace, bounds, mapped_count, view.column_width)
        } else {
            // a view that has never mapped is placed by the unweighted layout
            let targets = arrange::TiledArrangement {
                bounds,
                count: mapped_count.saturating_add(1),
                layout: workspace.layout,
                master_ratio: workspace.master_ratio,
                master_count: workspace.master_count,
                center_when_single_stack: self.center_when_single_stack,
                master_position: workspace.master_position,
                gaps: self.gaps_for(workspace),
                weights: &[],
                grid_weights: &[],
                grid_row_weights: &[],
                dwindle_ratios: &[],
            }
            .slots();
            let insertion = self.new_tiled_insertion_index(view.workspace)?;
            targets.into_iter().nth(projection.index_before(insertion))
        }?;
        Some(self.reserve_new_opening_group(id, slot))
    }

    pub(crate) fn focused(&self) -> Option<ViewId> {
        self.selected_workspace_id()
            .and_then(|id| self.workspace(id))
            .and_then(|workspace| workspace.focused)
            .filter(|id| self.is_focusable(*id))
    }

    pub(crate) fn keyboard_layout(&self, id: ViewId) -> Option<u32> {
        self.view(id).map(|view| view.keyboard_layout)
    }

    pub(crate) fn remember_keyboard_layout(&mut self, id: ViewId, layout: u32) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.keyboard_layout = layout;
        }
    }

    pub(crate) fn reset_keyboard_layouts(&mut self) {
        for view in &mut self.views {
            view.keyboard_layout = 0;
        }
    }

    pub(crate) fn is_mapped(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.lifecycle == ViewLifecycle::Mapped)
    }

    pub(crate) fn is_closing(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.closing.is_some())
    }

    pub(crate) fn mapped_view_id(&self, number: u64) -> Option<ViewId> {
        self.views
            .iter()
            .find(|view| view.id.number() == number && view.lifecycle == ViewLifecycle::Mapped)
            .map(|view| view.id)
    }

    /// true when this view is the only tiled view its layout presents
    pub(crate) fn is_layout_cover(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| self.monocle_tiled_top(view.workspace) == Some(id))
    }

    /// true while this view is still mapped on a workspace an output shows
    pub(crate) fn is_mapped_on_visible_workspace(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| {
            view.lifecycle == ViewLifecycle::Mapped
                && view.closing.is_none()
                && !view.minimized
                && self.special_allows_view(id)
                && self.special_parent_is_shown(id)
                && self.drawn_output_for_workspace(view.workspace).is_some()
        })
    }

    pub(crate) fn is_occluded_by_layout(&self, id: ViewId) -> bool {
        self.is_mapped_on_visible_workspace(id)
            && !self.is_visible(id)
            && self
                .view(id)
                .is_some_and(|view| self.cover_for_workspace(view.workspace).is_none())
    }

    /// Membership for XDG suspension. A cover alone leaves the client awake.
    /// `groups` comes from `group_memberships`, so a pass over every view walks each group once.
    pub(crate) fn xdg_membership(
        &self,
        id: ViewId,
        groups: &HashMap<ViewId, GroupMembership>,
    ) -> Option<XdgMembership> {
        let view = self
            .view(id)
            .filter(|view| view.lifecycle == ViewLifecycle::Mapped && view.closing.is_none())?;
        let excluded = view.minimized
            || !self.special_allows_view(id)
            || !self.special_parent_is_shown(id)
            || (view.mode == ViewMode::Tiled
                && view.presentation == ViewPresentation::Normal
                && groups.get(&id).is_some_and(|group| !group.shown));
        Some(if excluded {
            XdgMembership::Excluded
        } else if self.output_id_for_workspace(view.workspace).is_none() {
            XdgMembership::OffOutput
        } else {
            XdgMembership::Shown
        })
    }

    pub(crate) fn is_visible(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| self.drawn_output_for_workspace(view.workspace).is_some())
            && self.is_shown_in_workspace(id)
            && self.scratchpad_cover_obscuring(id).is_none()
    }

    /// layout visibility without requiring the workspace to be displayed
    pub(crate) fn is_shown_in_workspace(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| {
            view.lifecycle == ViewLifecycle::Mapped
                && !view.minimized
                && self.special_allows_view(id)
                && self.special_parent_is_shown(id)
                && self
                    .cover_for_workspace(view.workspace)
                    .is_none_or(|cover| cover == id || self.scratchpad_descendant_of(id, cover))
                && (view.mode != ViewMode::Tiled
                    || view.presentation != ViewPresentation::Normal
                    || self.group_shown(id).is_none_or(|shown| shown == id)
                        && (self.move_overlay() == Some(id)
                            || match self
                                .workspace(view.workspace)
                                .map(|workspace| workspace.layout)
                            {
                                Some(LayoutKind::Monocle) => {
                                    self.monocle_tiled_top(view.workspace) == Some(id)
                                }
                                Some(LayoutKind::Deck) => {
                                    let (masters, stack) = self.deck_tiled_slots(view.workspace);
                                    masters.contains(&id) || stack == Some(id)
                                }
                                Some(LayoutKind::Scrolling) => self.scrolling_slot_is_shown(id),
                                _ => true,
                            }))
        })
    }

    pub(crate) fn is_floating(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.mode == ViewMode::Floating)
    }

    pub(crate) fn workspace_for_view(&self, id: ViewId) -> Option<WorkspaceRef> {
        self.view(id).map(|view| view.workspace)
    }

    pub(crate) fn is_on_shown_workspace(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| self.output_id_for_workspace(view.workspace).is_some())
    }

    pub(crate) fn layout_for_view(&self, id: ViewId) -> Option<LayoutKind> {
        self.workspace(self.view(id)?.workspace)
            .map(|workspace| workspace.layout)
    }

    pub(crate) fn slide_tie_for_view(&self, id: ViewId) -> Option<SlideTie> {
        let view = self.view(id)?;
        if view.mode == ViewMode::Floating {
            return None;
        }
        let workspace = self.workspace(view.workspace)?;
        let slots = self.tiled_projection(view.workspace);
        let index = slots.views().position(|candidate| candidate == id)?;
        let count = slots.len();
        Some(SlideTie::for_slot(
            workspace.layout,
            workspace.master_position,
            workspace.strip_direction,
            index,
            count,
        ))
    }

    pub(crate) fn output_name_for_view(&self, id: ViewId) -> Option<&str> {
        let output = self.drawn_output_for_workspace(self.view(id)?.workspace)?;
        self.outputs
            .iter()
            .find(|record| record.id == output)
            .map(|record| record.name.as_str())
    }

    /// the output a view that is drawn nowhere is paced against
    pub(crate) fn pacing_output_name_for_view(&self, id: ViewId) -> Option<&str> {
        let output = match self.view(id)?.workspace {
            // a hidden workspace is drawn nowhere, so this output is a liveness
            // token rather than a destination: any live one will do
            WorkspaceRef::Special(_) => self.special_output(),
            WorkspaceRef::Scratchpad(_) => self.selected_output,
            WorkspaceRef::Numbered(workspace) => self
                .outputs
                .iter()
                .find(|output| output.workspace == Some(workspace))
                .map(|output| output.id)
                .or_else(|| workspace.output()),
        }?;
        self.outputs
            .iter()
            .find(|record| record.id == output)
            .map(|record| record.name.as_str())
    }

    pub(crate) fn workspace_snapshots(&self) -> Vec<WorkspaceSnapshot> {
        let mut members: HashMap<WorkspaceId, (Vec<ViewId>, bool)> = HashMap::new();
        for view in &self.views {
            if view.lifecycle == ViewLifecycle::Mapped
                && let Some(workspace) = view.workspace.numbered()
            {
                let entry = members.entry(workspace).or_default();
                entry.0.push(view.id);
                entry.1 |= view.urgent.is_some();
            }
        }
        self.workspaces
            .iter()
            .filter_map(|workspace| Some((workspace, workspace.id.numbered()?)))
            .filter(|(_, workspace)| self.workspace_reachable(*workspace))
            .map(|(record, workspace)| {
                let (windows, urgent) = members.remove(&workspace).unwrap_or_default();
                self.workspace_snapshot_for(record, workspace, windows, urgent)
            })
            .collect()
    }

    pub(crate) fn workspace_snapshot(
        &self,
        number: u8,
        output_name: Option<&str>,
    ) -> Result<Option<WorkspaceSnapshot>, WorkspaceSnapshotError> {
        let Some(workspace) = self
            .workspace_identity(number, output_name)?
            .filter(|workspace| self.workspace_reachable(*workspace))
        else {
            return Ok(None);
        };
        let Some(record) = self.workspace(workspace.into()) else {
            return Ok(None);
        };
        let (windows, urgent) = self.workspace_windows(workspace);
        Ok(Some(self.workspace_snapshot_for(
            record, workspace, windows, urgent,
        )))
    }

    pub(crate) fn workspace_identity(
        &self,
        number: u8,
        output_name: Option<&str>,
    ) -> Result<Option<WorkspaceId>, WorkspaceSnapshotError> {
        if let Some(output_name) = output_name {
            let output = self
                .outputs
                .iter()
                .find(|output| output.name == output_name)
                .ok_or(WorkspaceSnapshotError::OutputNotFound)?;
            let workspace = if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
                WorkspaceId::for_output(number, output.id)
            } else {
                WorkspaceId::shared(number)
            };
            return Ok(self
                .workspace(workspace.into())
                .filter(|_| self.workspace_enabled(workspace))
                .filter(|_| {
                    self.workspace_group_output_name(workspace).as_deref() == Some(output_name)
                })
                .map(|_| workspace));
        }
        let mut matches = self
            .workspaces
            .iter()
            .filter_map(|record| record.id.numbered())
            .filter(|workspace| {
                workspace.number() == number && self.workspace_reachable(*workspace)
            });
        let Some(workspace) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err(WorkspaceSnapshotError::Ambiguous);
        }
        Ok(Some(workspace))
    }

    fn workspace_windows(&self, workspace: WorkspaceId) -> (Vec<ViewId>, bool) {
        let mut windows = Vec::new();
        let mut urgent = false;
        for view in &self.views {
            if view.lifecycle == ViewLifecycle::Mapped
                && view.workspace == WorkspaceRef::Numbered(workspace)
            {
                windows.push(view.id);
                urgent |= view.urgent.is_some();
            }
        }
        (windows, urgent)
    }

    fn workspace_snapshot_for(
        &self,
        record: &WorkspaceRecord,
        workspace: WorkspaceId,
        windows: Vec<ViewId>,
        urgent: bool,
    ) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            id: workspace,
            protocol_id: workspace.output().map_or_else(
                || workspace.number().to_string(),
                |output| format!("{}@{}", workspace.number(), output.0),
            ),
            output_name: self.workspace_group_output_name(workspace),
            name: self
                .workspace_overrides
                .name(workspace.number())
                .map_or_else(|| workspace.number().to_string(), str::to_owned),
            urgent,
            active: self
                .outputs
                .iter()
                .any(|output| output.workspace == record.id.numbered()),
            layout: record.layout,
            open_as_floating: record
                .open_as_floating_override
                .unwrap_or_else(|| self.workspace_overrides.opens_floating(workspace.number())),
            master_position: record.master_position,
            windows,
        }
    }

    pub(crate) fn workspace_group_output_name(&self, id: WorkspaceId) -> Option<String> {
        let workspace = self.workspace(id.into())?;
        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
            return id
                .output()
                .or(workspace.home_output)
                .and_then(|home| self.outputs.iter().find(|output| output.id == home))
                .map(|output| output.name.clone());
        }
        self.outputs
            .iter()
            .find(|output| output.workspace == Some(id))
            .or_else(|| {
                workspace
                    .home_output
                    .and_then(|home| self.outputs.iter().find(|output| output.id == home))
            })
            .or_else(|| {
                self.selected_output
                    .and_then(|selected| self.outputs.iter().find(|output| output.id == selected))
            })
            .map(|output| output.name.clone())
    }

    pub(crate) fn selected_output_name(&self) -> Option<&str> {
        let selected = self.selected_output?;
        self.outputs
            .iter()
            .find(|output| output.id == selected)
            .map(|output| output.name.as_str())
    }

    pub(crate) fn bounds_for_view(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.view(id)?;
        if view.presentation == ViewPresentation::Fullscreen {
            self.full_bounds_for_workspace(view.workspace)
        } else {
            self.bounds_for_workspace(view.workspace)
        }
    }

    pub(crate) fn stacking_top_to_bottom(&self) -> impl Iterator<Item = ViewId> + '_ {
        let mut stacked = Vec::new();
        let visible_workspaces = self
            .visible_special
            .map(|visible| WorkspaceRef::Special(visible.id))
            .into_iter()
            .chain(
                self.scratchpad_refs()
                    .filter(|workspace| self.output_id_for_workspace(*workspace).is_some()),
            )
            .chain(
                self.outputs
                    .iter()
                    .filter_map(|output| output.workspace.map(WorkspaceRef::from))
                    .chain(
                        self.workspaces
                            .iter()
                            .filter(|workspace| {
                                self.output_id_for_workspace(workspace.id).is_none()
                                    && self.drawn_output_for_workspace(workspace.id).is_some()
                            })
                            .map(|workspace| workspace.id),
                    ),
            );
        for workspace_id in visible_workspaces {
            if workspace_id.numbered().is_some()
                && self
                    .output_id_for_workspace(workspace_id)
                    .is_some_and(|output| self.scratchpad_cover_on_output(output).is_some())
            {
                continue;
            }
            let Some(workspace) = self.workspace(workspace_id) else {
                continue;
            };
            if let Some(cover) = self.cover_for_workspace(workspace.id) {
                if workspace.id.is_scratchpad() {
                    stacked.extend(workspace.floating_stack.iter().rev().copied().filter(|id| {
                        self.is_focusable(*id) && self.scratchpad_descendant_of(*id, cover)
                    }));
                }
                if self.group_shown(cover).is_none_or(|shown| shown == cover) {
                    stacked.push(cover);
                }
                continue;
            }
            let mut ordered = Vec::new();
            ordered.extend(
                workspace
                    .floating_stack
                    .iter()
                    .rev()
                    .copied()
                    .filter(|id| self.is_focusable(*id)),
            );
            if workspace.layout == LayoutKind::Monocle {
                ordered.extend(self.monocle_tiled_top(workspace.id));
            } else if workspace.layout == LayoutKind::Deck {
                let (mut visible, stack) = self.deck_tiled_slots(workspace.id);
                visible.extend(stack);
                ordered.extend(
                    self.recent_in_workspace(workspace.id)
                        .into_iter()
                        .filter(|id| visible.contains(id)),
                );
                for id in visible {
                    if !ordered.contains(&id) {
                        ordered.push(id);
                    }
                }
            } else {
                ordered.extend(
                    self.recent_in_workspace(workspace.id)
                        .into_iter()
                        .filter(|id| self.is_focusable(*id) && !self.is_floating(*id)),
                );
                for id in workspace
                    .tiled_order
                    .iter()
                    .copied()
                    .filter(|id| self.is_focusable(*id) && !self.is_floating(*id))
                {
                    if !ordered.contains(&id) {
                        ordered.push(id);
                    }
                }
            }
            if let Some(id) = self
                .move_overlay()
                .filter(|id| self.workspace_for_view(*id) == Some(workspace_id))
                && self.is_focusable(id)
                && !ordered.contains(&id)
            {
                ordered.insert(0, id);
            }
            ordered.sort_by_key(|id| match self.stacking_class(*id) {
                StackingClass::Above => 0,
                StackingClass::Normal => 1,
                StackingClass::Below => 2,
            });
            // ordinary workspaces need no group projection during stacking
            let projection = self
                .views
                .iter()
                .any(|view| view.workspace == workspace_id && view.group.is_some())
                .then(|| self.tiled_projection(workspace_id));
            stacked.extend(ordered.into_iter().filter(|id| {
                if let Some(visual) = self
                    .tiled_move_visual
                    .filter(|visual| self.lifted_member(*id, *visual))
                {
                    return *id == visual.view_id;
                }
                projection
                    .as_ref()
                    .and_then(|projection| {
                        projection
                            .slots
                            .iter()
                            .find(|slot| slot.group.is_some() && slot.members.contains(id))
                    })
                    .is_none_or(|slot| slot.view == *id)
            }));
        }
        self.merge_scratchpad_floating_stack(&mut stacked);
        stacked.into_iter()
    }

    pub(crate) fn stacking_class(&self, id: ViewId) -> StackingClass {
        self.view(id)
            .map(|view| view.stacking_override.unwrap_or(view.stacking))
            .unwrap_or_default()
    }

    /// updates the window or opening-rule baseline below a user override
    pub(crate) fn set_stacking_class(&mut self, id: ViewId, class: StackingClass) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        let before = view.stacking_override.unwrap_or(view.stacking);
        if view.stacking == class {
            return false;
        }
        view.stacking = class;
        before != view.stacking_override.unwrap_or(view.stacking)
    }

    /// toggles one user stacking override against the ordinary class
    pub(crate) fn toggle_stacking_override(&mut self, id: ViewId, class: StackingClass) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        let current = view.stacking_override.unwrap_or(view.stacking);
        let target = if current == class {
            StackingClass::Normal
        } else {
            class
        };
        view.stacking_override = (target != view.stacking).then_some(target);
        current != target
    }

    /// drops every user stacking override and reports a visible order change
    pub(crate) fn clear_stacking_overrides(&mut self) -> bool {
        self.views.iter_mut().fold(false, |changed, view| {
            let before = view.stacking_override.unwrap_or(view.stacking);
            view.stacking_override = None;
            changed || before != view.stacking
        })
    }

    pub(crate) fn has_stacking_overrides(&self) -> bool {
        self.views
            .iter()
            .any(|view| view.stacking_override.is_some())
    }

    pub(crate) fn set_auto_focus_on_map(&mut self, id: ViewId, focus: bool) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.auto_focus_on_map = focus;
        }
    }

    pub(crate) fn auto_focus_on_map(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.auto_focus_on_map)
    }

    fn active_workspace_id(&self) -> WorkspaceRef {
        self.selected_workspace_id()
            .filter(|workspace| !workspace.is_scratchpad())
            .or_else(|| {
                self.selected_numbered_workspace_id()
                    .map(WorkspaceRef::from)
            })
            .unwrap_or_else(|| DEFAULT_WORKSPACE.into())
    }

    // revoke at the mutation boundary: a later action in this turn may
    // return to the old output before the event-loop observer runs
    fn set_selected_output(&mut self, output: Option<OutputId>) {
        if self.selected_output != output {
            self.selected_output = output;
            self.cancel_stale_scratchpad_reveals();
        }
    }

    pub(crate) fn selected_workspace_id(&self) -> Option<WorkspaceRef> {
        if self.special_workspace_active() {
            return self
                .visible_special
                .map(|visible| WorkspaceRef::Special(visible.id));
        }
        let selected = self.selected_output?;
        if let Some(id) = self.focused_scratchpad
            && self.scratchpad_output(id) == Some(selected)
        {
            return Some(WorkspaceRef::Scratchpad(id));
        }

        if let Some(cover) = self.scratchpad_cover_on_output(selected) {
            return self.workspace_for_view(cover);
        }

        self.outputs
            .iter()
            .find(|output| output.id == selected)
            .and_then(|output| output.workspace)
            .map(WorkspaceRef::from)
    }

    fn selected_numbered_workspace_id(&self) -> Option<WorkspaceId> {
        let selected = self.selected_output?;
        self.outputs
            .iter()
            .find(|output| output.id == selected)
            .and_then(|output| output.workspace)
    }

    fn view(&self, id: ViewId) -> Option<&ViewRecord> {
        // ids only grow and nothing reorders the list, so it stays sorted
        let index = self.views.binary_search_by_key(&id, |view| view.id).ok()?;
        self.views.get(index)
    }

    fn workspace(&self, id: WorkspaceRef) -> Option<&WorkspaceRecord> {
        if let WorkspaceRef::Scratchpad(id) = id {
            return self.scratchpad_record(id);
        }
        if let Some(special) = id.special() {
            return self
                .specials
                .iter()
                .find(|candidate| candidate.id == special)
                .map(|special| &special.workspace);
        }
        self.workspaces.iter().find(|workspace| workspace.id == id)
    }

    pub(crate) fn workspace_enabled(&self, id: WorkspaceId) -> bool {
        id.number() <= self.workspace_count
    }

    fn workspace_mut(&mut self, id: WorkspaceRef) -> Option<&mut WorkspaceRecord> {
        if let WorkspaceRef::Scratchpad(id) = id {
            return self.scratchpad_record_mut(id);
        }
        if let Some(special) = id.special() {
            return self
                .specials
                .iter_mut()
                .find(|candidate| candidate.id == special)
                .map(|special| &mut special.workspace);
        }
        self.workspaces
            .iter_mut()
            .find(|workspace| workspace.id == id)
    }

    fn bounds_for_workspace(&self, id: WorkspaceRef) -> Option<LayoutRect> {
        self.output_id_for_workspace(id)
            .and_then(|output| self.outputs.iter().find(|record| record.id == output))
            .map(|output| output.bounds_for_workspace(id))
            .or_else(|| {
                self.workspace(id)
                    .and_then(|workspace| workspace.last_bounds)
            })
    }

    fn full_bounds_for_workspace(&self, id: WorkspaceRef) -> Option<LayoutRect> {
        self.output_id_for_workspace(id)
            .and_then(|output| self.outputs.iter().find(|candidate| candidate.id == output))
            .map(|output| output.bounds)
            .or_else(|| {
                self.workspace(id)
                    .and_then(|workspace| workspace.last_full_bounds)
            })
    }

    fn is_focusable(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.lifecycle == ViewLifecycle::Mapped && !view.minimized)
            && self.special_allows_view(id)
            && self.special_parent_is_shown(id)
    }

    fn participates_in_layout(&self, id: ViewId) -> bool {
        self.is_focusable(id) && !self.is_closing(id)
    }

    fn monocle_tiled_top(&self, workspace_id: WorkspaceRef) -> Option<ViewId> {
        let workspace = self.workspace(workspace_id)?;
        if workspace.layout != LayoutKind::Monocle {
            return None;
        }
        self.most_recent(
            self.tiled_projection(workspace_id)
                .views()
                .filter(|id| self.is_normal_tiled_participant(*id)),
        )
    }

    /// a deck's drawn masters and the one stack member it shows
    fn deck_tiled_slots(&self, workspace_id: WorkspaceRef) -> (Vec<ViewId>, Option<ViewId>) {
        if self
            .workspace(workspace_id)
            .map(|workspace| workspace.layout)
            != Some(LayoutKind::Deck)
        {
            return (Vec::new(), None);
        }
        let tiles = self.laid_out_tiles(workspace_id);
        let (masters, stack) = tiles.split_at(self.master_area_len(workspace_id, tiles.len()));
        let masters = masters
            .iter()
            .copied()
            .filter(|id| self.is_normal_tiled_participant(*id))
            .collect();
        let stack = self.most_recent(
            stack
                .iter()
                .copied()
                .filter(|id| self.is_normal_tiled_participant(*id)),
        );
        (masters, stack)
    }

    fn is_normal_tiled_participant(&self, id: ViewId) -> bool {
        self.participates_in_tiled_layout(id)
            && self.view(id).is_some_and(|view| {
                view.mode == ViewMode::Tiled && view.presentation == ViewPresentation::Normal
            })
    }

    fn output_id_for_workspace(&self, id: WorkspaceRef) -> Option<OutputId> {
        if let WorkspaceRef::Scratchpad(id) = id {
            return self.scratchpad_output(id);
        }
        if id.is_special() {
            // only special workspace that is shown is on an output
            return (self.visible_special_ref() == Some(id))
                .then(|| self.special_output())
                .flatten();
        }
        let numbered = id.numbered()?;
        self.outputs
            .iter()
            .find(|output| output.workspace == Some(numbered))
            .map(|output| output.id)
    }

    fn remember_focus(&mut self, workspace: WorkspaceRef, id: ViewId) {
        self.cancel_scratchpad_reveals_except(id);
        self.focused_scratchpad = match workspace {
            WorkspaceRef::Scratchpad(id) => Some(id),
            _ => None,
        };
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.focused = Some(id);
        }
        self.open_focus_debounce(id, std::time::Instant::now());
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.urgent = None;
        }
    }

    fn raise_floating(&mut self, workspace: WorkspaceRef, id: ViewId) {
        if !self.is_floating(id) {
            return;
        }
        self.mark_floating_raised(id);
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.floating_stack.retain(|stacked| *stacked != id);
            workspace.floating_stack.push(id);
        }
    }
}
