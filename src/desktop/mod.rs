use sweets_config::SpecialName;

use crate::layout::{
    self, LayoutBorder, LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, LayoutStyleOverrides,
    MasterPosition, MasterRatio, SlideTie,
};

mod arrange;
mod border;
mod dialog;
mod floating;
mod fullscreen;
mod layout_config;
mod lifecycle;
mod navigation;
mod opening;
mod output;
mod pin;
mod placement;
mod presentation;
mod recency;
mod reset;
mod resize;
mod scrolling;
mod snap;
mod special;
mod workspace;

pub(crate) use floating::{GrabKind, ResizeEdge};
pub(crate) use navigation::{CycleDirection, Direction};
pub(crate) use output::{
    OutputPlacement, OutputPlacementError, OutputPlacementInput, resolve_output_placements,
};
pub(crate) use placement::{TiledMove, TiledMoveAnchor};
pub(crate) use reset::LayoutResetScope;
pub(crate) use resize::{ResizeAxis, ResizeDirection, TiledResize};
pub(crate) use scrolling::{ColumnEdge, ColumnSide};

const WORKSPACE_COUNT: u8 = sweets_config::WORKSPACE_COUNT_MAX;
const DEFAULT_WORKSPACE: WorkspaceId = WorkspaceId::shared(1);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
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
}

/// Handle identifying one named special workspace for the length of its record
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SpecialId(u16);

impl SpecialId {
    fn number(self) -> u16 {
        self.0
    }
}

/// One named special workspace and the desktop state it owns
struct SpecialWorkspace {
    id: SpecialId,
    name: SpecialName,
    workspace: WorkspaceRecord,
}

/// The special workspace currently shown, and the output hosting it
#[derive(Clone, Copy)]
struct VisibleSpecial {
    id: SpecialId,
    output: OutputId,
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
            Self::Special(_) => None,
        }
    }

    pub(crate) fn is_special(self) -> bool {
        matches!(self, Self::Special(_))
    }

    fn special(self) -> Option<SpecialId> {
        match self {
            Self::Special(id) => Some(id),
            Self::Numbered(_) => None,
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
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorkspaceSnapshot {
    pub(crate) id: WorkspaceId,
    pub(crate) protocol_id: String,
    pub(crate) output_name: Option<String>,
    pub(crate) active: bool,
    pub(crate) layout: LayoutKind,
    pub(crate) master_position: MasterPosition,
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
            name,
            bounds,
        }
    }

    pub(crate) fn bounds(&self) -> LayoutRect {
        self.bounds
    }

    #[cfg(test)]
    fn test(name: &str, bounds: LayoutRect) -> Self {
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

/// Content-size bounds an immutable opening rule placed on one view
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RuleSizeBounds {
    pub(crate) minimum: Option<sweets_config::RuleSize>,
    pub(crate) maximum: Option<sweets_config::RuleSize>,
}

impl RuleSizeBounds {
    fn is_empty(self) -> bool {
        self.minimum.is_none() && self.maximum.is_none()
    }

    /// Overlays these bounds onto the client's own hints for one work area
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
        opening::resolve_length(size.width(), bounds.size.0),
        opening::resolve_length(size.height(), bounds.size.1),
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

struct ViewRecord {
    id: ViewId,
    workspace: WorkspaceRef,
    lifecycle: ViewLifecycle,
    closing: bool,
    mode: ViewMode,
    presentation: ViewPresentation,
    minimized: bool,
    target: Option<LayoutRect>,
    floating_geometry: Option<LayoutRect>,
    stack_weight: u32,
    grid_weight: u32,
    urgent: Option<UrgencyMark>,
    /// Where this view sits in the desktop-wide recency order
    focus_mark: Option<recency::FocusMark>,
    borderless: bool,
    size_hints: WindowSizeHints,
    rule_size_bounds: RuleSizeBounds,
    stacking: StackingClass,
    auto_focus_on_map: bool,
    pinned: Option<OutputId>,
    /// The tiled slot this view left, so a move back can restore it
    slot_memory: Option<SlotMemory>,
    /// The scrolling column this view belongs to, dormant under other layouts
    column: Option<scrolling::ColumnId>,
}

/// The order in which a view was marked urgent
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct UrgencyMark(u64);

/// The tiled slot a view occupied in the workspace it was moved out of
#[derive(Clone, Copy)]
struct SlotMemory {
    workspace: WorkspaceRef,
    after: Option<ViewId>,
}

struct WorkspaceRecord {
    id: WorkspaceRef,
    tiled_order: Vec<ViewId>,
    floating_stack: Vec<ViewId>,
    focused: Option<ViewId>,
    layout: LayoutKind,
    layout_overridden: bool,
    master_ratio: MasterRatio,
    master_ratio_overridden: bool,
    master_position: MasterPosition,
    master_position_overridden: bool,
    dwindle_ratios: Vec<MasterRatio>,
    grid_row_weights: Vec<u32>,
    home_output: Option<OutputId>,
    last_bounds: Option<LayoutRect>,
    /// Which part of the strip a scrolling workspace shows, dormant otherwise
    scroll_camera: Option<scrolling::ScrollCamera>,
}

impl WorkspaceRecord {
    fn new(
        id: WorkspaceRef,
        layout: LayoutKind,
        master_ratio: MasterRatio,
        master_position: MasterPosition,
    ) -> Self {
        Self {
            id,
            tiled_order: Vec::new(),
            floating_stack: Vec::new(),
            focused: None,
            layout,
            layout_overridden: false,
            master_ratio,
            master_ratio_overridden: false,
            master_position,
            master_position_overridden: false,
            dwindle_ratios: Vec::new(),
            grid_row_weights: Vec::new(),
            home_output: None,
            last_bounds: None,
            scroll_camera: None,
        }
    }
}

struct OutputRecord {
    id: OutputId,
    identity: OutputIdentity,
    name: String,
    bounds: LayoutRect,
    /// Work area reported by the layer scene, before struts are removed
    work_area_source: LayoutRect,
    work_area: LayoutRect,
    workspace: Option<WorkspaceId>,
    previous_workspace: Option<WorkspaceId>,
}

struct OutputMemory {
    id: OutputId,
    identity: OutputIdentity,
    name: String,
    workspace: Option<WorkspaceId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct WorkspacePin {
    workspace: WorkspaceId,
    monitor: String,
}

pub(crate) struct DesktopState {
    views: Vec<ViewRecord>,
    workspaces: Vec<WorkspaceRecord>,
    specials: Vec<SpecialWorkspace>,
    /// Names the accepted configuration addresses; a record outside this set
    /// survives only while it holds windows or is shown
    configured_names: Vec<SpecialName>,
    next_special_id: u16,
    workspace_count: u8,
    workspace_mode: sweets_config::WorkspaceMode,
    default_layout: LayoutKind,
    default_master_ratio: MasterRatio,
    default_master_position: MasterPosition,
    new_window: sweets_config::NewWindowPlacement,
    reorder_ratio: sweets_config::ReorderRatio,
    floating_step: u16,
    layout_cycle: Vec<LayoutKind>,
    outputs: Vec<OutputRecord>,
    output_memory: Vec<OutputMemory>,
    workspace_pins: Vec<WorkspacePin>,
    gaps: LayoutGaps,
    struts: LayoutEdges,
    border: LayoutBorder,
    layout_styles: LayoutStyleOverrides,
    selected_output: Option<OutputId>,
    visible_special: Option<VisibleSpecial>,
    minimized_order: Vec<ViewId>,
    tiled_move_visual: Option<placement::TiledMoveVisual>,
    move_overlay: Option<placement::MoveOverlay>,
    snap: sweets_config::SnapConfig,
    scrolling: sweets_config::ScrollingConfig,
    next_column_id: u64,
    floating_snap: Option<snap::FloatingSnap>,
    next_view_id: u64,
    next_output_id: u64,
    next_urgency_mark: u64,
    next_focus_mark: u64,
    /// The focus whose debounce has not resolved yet
    pending_focus: Option<recency::PendingFocus>,
    focus_debounce: std::time::Duration,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self::new(
            LayoutKind::default(),
            MasterRatio::default(),
            MasterPosition::default(),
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
        master_position: MasterPosition,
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
                            master_position,
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            },
            specials: Vec::new(),
            configured_names: Vec::new(),
            next_special_id: 1,
            workspace_count: WORKSPACE_COUNT,
            workspace_mode,
            default_layout: layout,
            default_master_ratio: master_ratio,
            default_master_position: master_position,
            new_window: sweets_config::NewWindowPlacement::default(),
            reorder_ratio: sweets_config::ReorderRatio::default(),
            floating_step: sweets_config::LayoutConfig::default().floating_step(),
            snap: sweets_config::SnapConfig::default(),
            scrolling: sweets_config::ScrollingConfig::default(),
            next_column_id: 1,
            floating_snap: None,
            layout_cycle: LayoutKind::ALL.to_vec(),
            outputs: Vec::new(),
            output_memory: Vec::new(),
            workspace_pins: Vec::new(),
            gaps,
            struts: LayoutEdges::default(),
            border,
            layout_styles: LayoutStyleOverrides::default(),
            selected_output: None,
            visible_special: None,
            minimized_order: Vec::new(),
            tiled_move_visual: None,
            move_overlay: None,
            next_view_id: 1,
            next_output_id: 1,
            next_urgency_mark: 1,
            next_focus_mark: 1,
            pending_focus: None,
            focus_debounce: std::time::Duration::ZERO,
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

    /// Client size hints for `id` with its immutable rule bounds applied
    pub(crate) fn effective_size_hints(&self, id: ViewId) -> WindowSizeHints {
        let Some(view) = self.view(id) else {
            return WindowSizeHints::default();
        };
        view.rule_size_bounds
            .overlay(view.size_hints, self.bounds_for_view(id))
    }

    /// Records the immutable rule size bounds resolved for one opening view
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

    pub(crate) fn replace_snap(&mut self, snap: sweets_config::SnapConfig) -> bool {
        if self.snap == snap {
            return false;
        }
        // An active grab keeps the policy it sampled at its start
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
        self.workspace_pins = rules
            .iter()
            .filter_map(|rule| {
                WorkspaceId::from_number(rule.number()).map(|workspace| WorkspacePin {
                    workspace,
                    monitor: rule.monitor().to_owned(),
                })
            })
            .collect();
        self.workspace_pins
            .sort_by_key(|pin| pin.workspace.number());
    }

    pub(crate) fn focus(&mut self, id: ViewId) -> bool {
        let Some(view) = self.views.iter().find(|view| {
            view.id == id
                && view.lifecycle == ViewLifecycle::Mapped
                && !view.closing
                && !view.minimized
        }) else {
            return false;
        };
        let workspace = view.workspace;
        if self
            .cover_for_workspace(workspace)
            .is_some_and(|cover| cover != id)
        {
            return false;
        }
        let Some(output) = self.output_id_for_workspace(workspace) else {
            return false;
        };
        let previous = self.focused();
        let previous_output = self.selected_output;
        self.selected_output = Some(output);
        self.remember_focus(workspace, id);
        self.raise_floating(workspace, id);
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
        self.initial_tiled_target(id)
    }

    fn initial_tiled_target(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.view(id)?;
        let bounds = self.bounds_for_workspace(view.workspace)?;
        let mapped_count = self
            .workspace(view.workspace)?
            .tiled_order
            .iter()
            .filter(|id| self.participates_in_tiled_layout(**id))
            .count();
        let workspace = self.workspace(view.workspace)?;
        let gaps = self.layout_styles.gaps(workspace.layout, self.gaps);
        let arrange = match workspace.layout {
            LayoutKind::Tile => layout::master_stack,
            LayoutKind::Monocle => layout::monocle,
            LayoutKind::Centered => layout::centered,
            LayoutKind::Grid => layout::grid,
            LayoutKind::Columns => layout::columns,
            LayoutKind::Deck => layout::deck,
            LayoutKind::Dwindle => layout::dwindle,
            LayoutKind::Scrolling => {
                return self.scrolling_initial_target(view.workspace, bounds, mapped_count);
            }
        };
        let targets = arrange(
            bounds,
            mapped_count.saturating_add(1),
            workspace.master_ratio,
            workspace.master_position,
            gaps,
        );
        match self.new_window {
            sweets_config::NewWindowPlacement::Master => targets.into_iter().next(),
            sweets_config::NewWindowPlacement::Stack => targets.into_iter().last(),
        }
    }

    pub(crate) fn focused(&self) -> Option<ViewId> {
        self.selected_workspace_id()
            .and_then(|id| self.workspace(id))
            .and_then(|workspace| workspace.focused)
            .filter(|id| self.is_focusable(*id))
    }

    pub(crate) fn is_mapped(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.lifecycle == ViewLifecycle::Mapped)
    }

    pub(crate) fn is_closing(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.closing)
    }

    pub(crate) fn mapped_view_id(&self, number: u64) -> Option<ViewId> {
        self.views
            .iter()
            .find(|view| view.id.number() == number && view.lifecycle == ViewLifecycle::Mapped)
            .map(|view| view.id)
    }

    /// True when this view is the only tiled view its layout presents
    pub(crate) fn is_layout_cover(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| self.monocle_tiled_top(view.workspace) == Some(id))
    }

    /// True while this view is still mapped on a workspace an output shows
    pub(crate) fn is_mapped_on_visible_workspace(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| {
            view.lifecycle == ViewLifecycle::Mapped
                && !view.closing
                && !view.minimized
                && self.output_id_for_workspace(view.workspace).is_some()
        })
    }

    pub(crate) fn is_occluded_by_layout(&self, id: ViewId) -> bool {
        self.is_mapped_on_visible_workspace(id)
            && !self.is_visible(id)
            && self
                .view(id)
                .is_some_and(|view| self.cover_for_workspace(view.workspace).is_none())
    }

    pub(crate) fn is_visible(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| {
            view.lifecycle == ViewLifecycle::Mapped
                && !view.minimized
                && self.output_id_for_workspace(view.workspace).is_some()
                && self
                    .cover_for_workspace(view.workspace)
                    .is_none_or(|cover| cover == id)
                && (view.mode != ViewMode::Tiled
                    || view.presentation != ViewPresentation::Normal
                    || match self
                        .workspace(view.workspace)
                        .map(|workspace| workspace.layout)
                    {
                        Some(LayoutKind::Monocle) => {
                            self.monocle_tiled_top(view.workspace) == Some(id)
                        }
                        Some(LayoutKind::Deck) => {
                            let (master, stack) = self.deck_tiled_slots(view.workspace);
                            master == Some(id) || stack == Some(id)
                        }
                        Some(LayoutKind::Scrolling) => self.scrolling_slot_is_shown(id),
                        _ => true,
                    })
        })
    }

    pub(crate) fn is_floating(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.mode == ViewMode::Floating)
    }

    pub(crate) fn workspace_for_view(&self, id: ViewId) -> Option<WorkspaceRef> {
        self.view(id).map(|view| view.workspace)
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
        let mut slots = workspace
            .tiled_order
            .iter()
            .copied()
            .filter(|id| self.participates_in_tiled_layout(*id));
        let index = slots.by_ref().position(|candidate| candidate == id)?;
        let count = index.saturating_add(1).saturating_add(slots.count());
        Some(SlideTie::for_slot(
            workspace.layout,
            workspace.master_position,
            index,
            count,
        ))
    }

    pub(crate) fn output_name_for_view(&self, id: ViewId) -> Option<&str> {
        let output = self.output_id_for_workspace(self.view(id)?.workspace)?;
        self.outputs
            .iter()
            .find(|record| record.id == output)
            .map(|record| record.name.as_str())
    }

    /// The output a view that is drawn nowhere is paced against
    pub(crate) fn pacing_output_name_for_view(&self, id: ViewId) -> Option<&str> {
        let output = match self.view(id)?.workspace {
            // A hidden workspace is drawn nowhere, so this output is a liveness
            // token rather than a destination: any live one will do
            WorkspaceRef::Special(_) => self.special_output(),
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
        self.workspaces
            .iter()
            .filter_map(|workspace| Some((workspace, workspace.id.numbered()?)))
            .filter(|(_, workspace)| self.workspace_enabled(*workspace))
            .map(|(record, workspace)| self.workspace_snapshot_for(record, workspace))
            .collect()
    }

    pub(crate) fn workspace_snapshot(
        &self,
        number: u8,
        output_name: Option<&str>,
    ) -> Result<Option<WorkspaceSnapshot>, WorkspaceSnapshotError> {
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
            let Some(record) = self
                .workspace(workspace.into())
                .filter(|_| self.workspace_enabled(workspace))
            else {
                return Ok(None);
            };
            let snapshot = self.workspace_snapshot_for(record, workspace);
            return Ok((snapshot.output_name.as_deref() == Some(output_name)).then_some(snapshot));
        }

        let mut matches = self
            .workspaces
            .iter()
            .filter_map(|record| Some((record, record.id.numbered()?)))
            .filter(|(_, workspace)| {
                workspace.number() == number && self.workspace_enabled(*workspace)
            });
        let Some((record, workspace)) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err(WorkspaceSnapshotError::Ambiguous);
        }
        Ok(Some(self.workspace_snapshot_for(record, workspace)))
    }

    fn workspace_snapshot_for(
        &self,
        record: &WorkspaceRecord,
        workspace: WorkspaceId,
    ) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            id: workspace,
            protocol_id: workspace.output().map_or_else(
                || workspace.number().to_string(),
                |output| format!("{}@{}", workspace.number(), output.0),
            ),
            output_name: self.workspace_group_output_name(workspace),
            active: self
                .outputs
                .iter()
                .any(|output| output.workspace == record.id.numbered()),
            layout: record.layout,
            master_position: record.master_position,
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
        let mut ordered = Vec::new();
        let visible_workspaces = self
            .visible_special
            .map(|visible| WorkspaceRef::Special(visible.id))
            .into_iter()
            .chain(
                self.outputs
                    .iter()
                    .filter_map(|output| output.workspace.map(WorkspaceRef::from)),
            );
        for workspace_id in visible_workspaces {
            let Some(workspace) = self.workspace(workspace_id) else {
                continue;
            };
            if let Some(cover) = self.cover_for_workspace(workspace.id) {
                ordered.push(cover);
                continue;
            }
            let start = ordered.len();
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
                let (master, stack) = self.deck_tiled_slots(workspace.id);
                let visible = [master, stack];
                ordered.extend(
                    self.recent_in_workspace(workspace.id)
                        .into_iter()
                        .filter(|id| visible.contains(&Some(*id))),
                );
                for id in visible.into_iter().flatten() {
                    if !ordered[start..].contains(&id) {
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
                    if !ordered[start..].contains(&id) {
                        // ICCCM globally-active or no-input clients may be visible without ever
                        // entering focus history. Stacking is a presentation membership list,
                        // so it must still contain every mapped tiled view exactly once
                        ordered.push(id);
                    }
                }
            }
            ordered[start..].sort_by_key(|id| match self.stacking_class(*id) {
                StackingClass::Above => 0,
                StackingClass::Normal => 1,
                StackingClass::Below => 2,
            });
        }
        ordered.into_iter()
    }

    pub(crate) fn stacking_class(&self, id: ViewId) -> StackingClass {
        self.view(id).map(|view| view.stacking).unwrap_or_default()
    }

    pub(crate) fn set_stacking_class(&mut self, id: ViewId, class: StackingClass) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.stacking == class {
            return false;
        }
        view.stacking = class;
        true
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
            .unwrap_or_else(|| DEFAULT_WORKSPACE.into())
    }

    fn selected_workspace_id(&self) -> Option<WorkspaceRef> {
        if self.special_workspace_active() {
            return self
                .visible_special
                .map(|visible| WorkspaceRef::Special(visible.id));
        }
        let selected = self.selected_output?;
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
        self.views.iter().find(|view| view.id == id)
    }

    fn workspace(&self, id: WorkspaceRef) -> Option<&WorkspaceRecord> {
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
            .map(|output| output.work_area)
            .or_else(|| {
                self.workspace(id)
                    .and_then(|workspace| workspace.last_bounds)
            })
    }

    fn full_bounds_for_workspace(&self, id: WorkspaceRef) -> Option<LayoutRect> {
        let output = self.output_id_for_workspace(id)?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| output.bounds)
    }

    fn is_focusable(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.lifecycle == ViewLifecycle::Mapped && !view.minimized)
    }

    fn participates_in_layout(&self, id: ViewId) -> bool {
        self.is_focusable(id) && self.view(id).is_some_and(|view| !view.closing)
    }

    fn monocle_tiled_top(&self, workspace_id: WorkspaceRef) -> Option<ViewId> {
        let workspace = self.workspace(workspace_id)?;
        if workspace.layout != LayoutKind::Monocle {
            return None;
        }
        let candidates = workspace
            .tiled_order
            .iter()
            .copied()
            .filter(|id| self.is_normal_tiled_participant(*id))
            .collect::<Vec<_>>();
        self.most_recent(candidates.into_iter())
    }

    fn deck_tiled_slots(&self, workspace_id: WorkspaceRef) -> (Option<ViewId>, Option<ViewId>) {
        let Some(workspace) = self.workspace(workspace_id) else {
            return (None, None);
        };
        if workspace.layout != LayoutKind::Deck {
            return (None, None);
        }
        let master = workspace
            .tiled_order
            .iter()
            .copied()
            .find(|id| self.is_normal_tiled_participant(*id));
        let candidates = workspace
            .tiled_order
            .iter()
            .copied()
            .filter(|id| Some(*id) != master && self.is_normal_tiled_participant(*id))
            .collect::<Vec<_>>();
        let stack = self.most_recent(candidates.into_iter());
        (master, stack)
    }

    fn is_normal_tiled_participant(&self, id: ViewId) -> bool {
        self.participates_in_tiled_layout(id)
            && self.view(id).is_some_and(|view| {
                view.mode == ViewMode::Tiled && view.presentation == ViewPresentation::Normal
            })
    }

    fn output_id_for_workspace(&self, id: WorkspaceRef) -> Option<OutputId> {
        if id.is_special() {
            // Only the special workspace that is shown is on an output. Asking
            // `special_output()` alone would put every hidden one on the shown
            // one's host, which reads back as visible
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
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.floating_stack.retain(|stacked| *stacked != id);
            workspace.floating_stack.push(id);
        }
    }
}
