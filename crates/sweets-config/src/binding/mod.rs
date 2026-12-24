mod context;
pub use context::BindingContext;

pub(crate) mod emergency;
mod geometry;
mod hold;
pub(crate) mod indicator;
mod key;
mod launch;
pub(crate) mod lua;
mod mode;
mod modifier;
pub(crate) mod overlay;
pub(crate) mod pointer;
mod text;
mod trigger;

use std::{collections::HashSet, num::NonZeroUsize, sync::Arc, time::Duration};

use xkbcommon::xkb::keysyms;

use crate::{InputSelector, LayoutKind, SpecialName, origin::Origin};

pub use self::{
    geometry::FloatingGeometryPreset,
    hold::BindingHold,
    indicator::{ModeIndicatorConfig, ModeIndicatorPosition},
    launch::LaunchOverride,
    mode::{
        BINDING_MODE_LIMIT, BindingModeIndex, BindingModeName, BindingModeSet,
        BindingModeUnmatched, DEFAULT_BINDING_MODE,
    },
    overlay::BindingsOverlayConfig,
    trigger::{
        BindingButton, BindingKey, BindingKeyCode, BindingLayout, BindingModifiers, BindingScroll,
        BindingTrigger, ScrollDirection,
    },
};

pub(crate) use self::modifier::ModifierTemplate;
use self::{
    emergency::emergency_bindings,
    key::{KeyTemplate, parse_sequence},
    pointer::{PointerTemplate, TriggerKind, classify, parse_button, parse_scroll},
};

pub(crate) const CTRL: u8 = 1;
pub(crate) const SHIFT: u8 = 1 << 1;
pub(crate) const ALT: u8 = 1 << 2;
pub(crate) const SUPER: u8 = 1 << 3;
pub(crate) const ISO_LEVEL3_SHIFT: u8 = 1 << 4;
pub(crate) const ISO_LEVEL5_SHIFT: u8 = 1 << 5;
const BINDING_LIMIT: usize = 256;
pub const BINDING_ACTION_LIMIT: usize = 8;

/// modifier selected by `MOD` in a key specification
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModKey {
    Super,
    Alt,
}

impl ModKey {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("super") {
            Some(Self::Super)
        } else if name.eq_ignore_ascii_case("alt") {
            Some(Self::Alt)
        } else {
            None
        }
    }

    pub(crate) const fn bit(self) -> u8 {
        match self {
            Self::Super => SUPER,
            Self::Alt => ALT,
        }
    }
}

/// direction accepted by spatial binding actions
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// corner selected by a compositor-initiated floating resize
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ResizeCorner {
    #[default]
    Automatic,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ResizeCorner {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }
}

/// edge selection for a compositor initiated floating resize
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeMode {
    Corner(ResizeCorner),
    Horizontal,
    Vertical,
    Directional,
}

impl Default for ResizeMode {
    fn default() -> Self {
        Self::Corner(ResizeCorner::Automatic)
    }
}

impl ResizeMode {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Corner(corner) => corner.name(),
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
            Self::Directional => "directional",
        }
    }
}

/// side of scrolling column that a column action works toward
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColumnSide {
    Left,
    Right,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ColumnOutputTarget {
    Direction(Direction),
    Cycle(CycleDirection),
    Monitor(crate::MonitorSelector),
}

/// a position in scrolling strip order
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColumnTarget {
    First,
    Last,
    Position(NonZeroUsize),
}

/// forward or reverse cycle direction
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleDirection {
    Next,
    Previous,
}

/// action to take when there is no urgent window
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusUrgentFallback {
    None,
    Last,
}

/// Selects which kind of window a workspace focus binding should reach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusWindowMode {
    Floating,
    Tiled,
    Toggle,
}

impl FocusWindowMode {
    pub const fn action_name(self) -> &'static str {
        match self {
            Self::Floating => "focus_floating",
            Self::Tiled => "focus_tiled",
            Self::Toggle => "focus_floating_toggle",
        }
    }
}

/// candidate set offered by the recent-windows switcher
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecentWindowsScope {
    Workspace,
    Monitor,
    #[default]
    All,
}

/// optional narrowing of the switcher's frozen candidate list
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecentWindowsFilter {
    #[default]
    None,
    AppId,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RecentWindowsSelection {
    pub scope: RecentWindowsScope,
    pub filter: RecentWindowsFilter,
}

/// part of the selected workspace's gaps changed by a runtime action
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GapsTarget {
    #[default]
    Inner,
    Outer,
}

/// XKB group the keyboard_layout action selects
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardLayoutTarget {
    Cycle(CycleDirection),
    /// one-based position in `sweets.keyboard`'s `layout` list
    Index(u8),
}

impl KeyboardLayoutTarget {
    /// XKB compiles at most four groups and silently drops the rest, so a
    /// higher index could never name a layout the keymap holds.
    pub const MAX_INDEX: i32 = 4;
}

/// physical axis affected by a keyboard resize action
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeAxis {
    Horizontal,
    Vertical,
}

/// focused window resize direction
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeDirection {
    Grow,
    Shrink,
}

/// workspace set affected by a layout reset action
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutResetScope {
    Current,
    All,
}

/// which way a master-count action moves a workspace's master area
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MasterCountChange {
    Add,
    Remove,
}

/// validated direct process argv. No shell interpretation is performed
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectCommand {
    argv: Arc<[String]>,
    opening: Option<LaunchOverride>,
}

impl DirectCommand {
    pub(crate) fn new(argv: Vec<String>) -> Self {
        Self {
            argv: argv.into(),
            opening: None,
        }
    }

    /// one-shot opening values for a token-aware window launched by this command
    pub fn opening(&self) -> Option<LaunchOverride> {
        self.opening
    }

    /// complete argv, including the executable at index zero
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    pub fn program(&self) -> &str {
        // private constructor is used only after the parser has validated
        // a non-empty argv
        &self.argv[0]
    }

    /// arguments following the executable
    pub fn arguments(&self) -> &[String] {
        // same non-empty argv invariant makes this boundary valid
        &self.argv[1..]
    }
}

/// fully typed action stored in a binding
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BindingAction {
    GroupToggle,
    GroupLockToggle,
    /// Change only the focused group's tab-bar visibility.
    TabBar(crate::TabBarAction),
    GroupJoin(Direction),
    GroupLeave,
    Tab(crate::TabSelection),
    TabMove(CycleDirection),
    /// bounded ordered actions sharing one trigger and its options
    Actions(Arc<[BindingAction]>),
    /// consumes a press-triggered keyboard binding without a desktop action
    Noop,
    Spawn(DirectCommand),
    LaunchTerminal,
    Close,
    /// requests a polite close of the held recent-switcher selection without focusing it
    CloseRecentSelection,
    /// ends the focused window's process: SIGTERM, then SIGKILL
    ForceClose,
    Quit(QuitMode),
    ReloadConfig,
    DismissError,
    /// opens the overlay listing the active binding set
    ShowBindings,
    /// hides the cursor until physical pointer activity or an explicit show
    HideCursor,
    /// shows the cursor and restarts its inactivity deadline
    ShowCursor,
    SetMode(BindingModeIndex),
    ToggleShortcutsInhibit,
    /// flips whether the devices a selector matches deliver input
    ToggleInput(InputSelector),
    /// selects the active XKB group without changing the configured keymap
    SetKeyboardLayout(KeyboardLayoutTarget),
    ToggleFloating,
    ToggleAllFloating,
    ToggleOpenAsFloating,
    RaiseFloating,
    LowerFloating,
    ToggleStacking(StackingToggle),
    ToggleOpacity,
    /// Toggle Overview with an optional style for opening.
    ToggleOverview(Option<crate::OverviewStyle>),
    /// toggles direct window selection in an open Overview
    ToggleOverviewHints,
    ToggleGamingMode,
    ToggleDebugDamage,
    MonitorPower(MonitorPower, MonitorPowerTarget),
    TogglePin,
    Scratchpad {
        name: crate::ScratchpadName,
        action: crate::ScratchpadAction,
    },
    ToggleSpecialWorkspace {
        name: SpecialName,
        spawn: Option<DirectCommand>,
    },
    MoveToSpecialWorkspace(SpecialName),
    SelectSpecialWorkspace {
        name: SpecialName,
        action: crate::SpecialViewAction,
    },
    SwitchToPreviousWorkspace,
    SwitchRelativeWorkspace(CycleDirection),
    MoveToRelativeWorkspace(CycleDirection, Option<bool>),
    ToggleFullscreen,
    /// tells the focused window it is fullscreen without moving it
    ToggleWindowedFullscreen,
    ToggleMaximize,
    Minimize,
    RestoreMinimized,
    FocusCycle(CycleDirection),
    FocusLast(Option<RecentWindowsSelection>),
    FocusWindowMode(FocusWindowMode),
    RecentWindows {
        direction: CycleDirection,
        selection: RecentWindowsSelection,
    },
    FocusUrgent(FocusUrgentFallback),
    /// focuses a live match, or launches its command when none exists
    FocusWindow {
        matcher: Arc<crate::RuleMatcher>,
        spawn: Option<DirectCommand>,
    },
    SwapWithMaster,
    RotateStack(CycleDirection),
    MoveCycle(CycleDirection),
    FocusMaster,
    CenterWindow,
    CenterVisibleColumns,
    SetFloatingGeometry(Arc<FloatingGeometryPreset>),
    ConsumeOrExpel(ColumnSide),
    MoveColumn(ColumnSide),
    MoveColumnTo(ColumnTarget),
    FocusColumn(ColumnTarget),
    StripStep(CycleDirection),
    SetColumnWidth(crate::ColumnWidth),
    CycleColumnWidth(CycleDirection),
    CycleMemberSize(CycleDirection),
    ResetMemberSize,
    ToggleFullWidth,
    ExpandColumn,
    CycleLayout(CycleDirection),
    ResetLayout(LayoutResetScope),
    ChangeGaps {
        target: GapsTarget,
        direction: ResizeDirection,
    },
    ToggleGaps,
    CycleMasterPosition(CycleDirection),
    ChangeMasterCount(MasterCountChange),
    SetLayout(LayoutKind),
    FocusDirection(Direction),
    FocusOrWorkspace(Direction),
    FocusOutput(Direction),
    FocusOutputTarget(crate::MonitorSelector),
    FocusOutputCycle(CycleDirection),
    SwapWorkspaceOutput(Direction),
    SwapWorkspaceOutputCycle(CycleDirection),
    MoveDirection(Direction),
    MoveOrWorkspace(Direction, Option<bool>),
    MoveToOutput(Direction),
    MoveToOutputTarget(crate::MonitorSelector),
    MoveToOutputCycle(CycleDirection),
    MoveToOutputKeepNumber(Direction),
    MoveToOutputCycleKeepNumber(CycleDirection),
    SwitchWorkspace {
        number: u8,
        spawn: Option<DirectCommand>,
    },
    SwitchToEmptyWorkspace,
    MoveToWorkspace(u8, Option<bool>),
    MoveColumnToWorkspace(u8, Option<bool>),
    MoveColumnToOutput(ColumnOutputTarget),
    MoveToEmptyWorkspace(Option<bool>),
    ResizeFocused {
        axis: ResizeAxis,
        direction: ResizeDirection,
    },
    MoveFloating(Direction),
    MoveFloatingToEdge(Direction),
    GrowFloatingToEdge(Direction),
    ResizeFloating {
        axis: ResizeAxis,
        direction: ResizeDirection,
    },
    MoveWindow,
    PanStrip,
    ResizeWindow {
        keep_aspect: bool,
        mode: ResizeMode,
    },
}

/// How a quit binding should end the session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuitMode {
    Confirm,
    Now,
    CloseWindows,
}

/// stacking class a binding toggles against the normal class
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackingToggle {
    Above,
    Below,
}

/// Temporary output power change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MonitorPower {
    On,
    Off,
    Toggle,
}

/// The enabled outputs a power binding can address, including powered-off ones.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MonitorPowerTarget {
    Selected,
    All,
    Output(crate::MonitorSelector),
}

impl BindingAction {
    /// individual actions, or this action itself when it is not a list
    pub fn members(&self) -> &[Self] {
        match self {
            Self::Actions(actions) => actions,
            action => std::slice::from_ref(action),
        }
    }

    pub(crate) const fn requires_button(&self) -> bool {
        matches!(
            self,
            Self::MoveWindow | Self::PanStrip | Self::ResizeWindow { .. }
        )
    }
}

/// minimum interval between two runs of one binding
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BindingCooldown(u16);

impl BindingCooldown {
    pub const MAX_MILLIS: i32 = 5_000;

    pub(crate) const fn from_millis(millis: u16) -> Self {
        Self(millis)
    }

    pub const fn interval(self) -> Duration {
        Duration::from_millis(self.0 as u64)
    }

    const fn is_set(self) -> bool {
        self.0 != 0
    }
}

/// plain text label for one binding, retained for a cheat sheet
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingDescription(Arc<str>);

impl BindingDescription {
    pub const MAX_BYTES: usize = 128;

    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        binding_label(text, "description", Self::MAX_BYTES).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn binding_label(text: &str, field: &str, max_bytes: usize) -> Result<Arc<str>, String> {
    if text.trim().is_empty() {
        return Err(format!("binding option {field} must not be empty"));
    }
    if text.len() > max_bytes {
        return Err(format!(
            "binding option {field} exceeds the {max_bytes}-byte limit"
        ));
    }
    if text.chars().any(char::is_control)
        || (field == "category" && text.contains(['\u{2028}', '\u{2029}']))
    {
        return Err(format!(
            "binding option {field} must be one line without control characters"
        ));
    }
    Ok(Arc::from(text))
}

/// behavior declared after a bindings action. A redeclaration replaces all of
/// it together with the action
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BindingOptions {
    pub(crate) context: BindingContext,
    pub(crate) layout: BindingLayout,
    pub(crate) allow_when_locked: bool,
    pub(crate) all_modes: bool,
    pub(crate) allow_inhibiting: bool,
    pub(crate) allow_extra_modifiers: bool,
    pub(crate) cooldown: BindingCooldown,
    pub(crate) repeat: bool,
    pub(crate) hold: Option<Arc<BindingHold>>,
    pub(crate) release: Option<Arc<BindingAction>>,
    pub(crate) on_release: bool,
    pub(crate) show_in_overlay: bool,
    pub(crate) description: Option<BindingDescription>,
    pub(crate) category: Option<Arc<str>>,
}

impl Default for BindingOptions {
    fn default() -> Self {
        Self {
            context: BindingContext::All,
            layout: BindingLayout::default(),
            allow_when_locked: false,
            all_modes: false,
            allow_inhibiting: true,
            allow_extra_modifiers: false,
            cooldown: BindingCooldown::default(),
            repeat: false,
            hold: None,
            release: None,
            on_release: false,
            show_in_overlay: true,
            description: None,
            category: None,
        }
    }
}

/// one canonical trigger sequence and its typed action
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding {
    sequence: Arc<[BindingTrigger]>,
    action: BindingAction,
    options: BindingOptions,
}

impl Binding {
    pub(crate) fn new(trigger: BindingTrigger, action: BindingAction) -> Self {
        Self {
            sequence: Arc::from([trigger]),
            action,
            options: BindingOptions::default(),
        }
    }

    fn from_sequence(sequence: Vec<BindingTrigger>, bind: ResolvedBind) -> Self {
        debug_assert!(!sequence.is_empty());
        Self {
            sequence: sequence.into(),
            action: bind.action,
            options: bind.options,
        }
    }

    pub fn sequence(&self) -> &[BindingTrigger] {
        &self.sequence
    }

    pub fn action(&self) -> &BindingAction {
        &self.action
    }

    pub fn context(&self) -> BindingContext {
        self.options.context
    }

    pub fn layout_dependent(&self) -> bool {
        self.options.layout == BindingLayout::Current
    }

    pub fn allows_when_locked(&self) -> bool {
        self.options.allow_when_locked
    }

    pub fn allows_inhibiting(&self) -> bool {
        self.options.allow_inhibiting
    }

    pub fn allows_extra_modifiers(&self) -> bool {
        self.options.allow_extra_modifiers
    }

    pub fn applies_in_all_modes(&self) -> bool {
        self.options.all_modes
    }

    pub fn cooldown(&self) -> BindingCooldown {
        self.options.cooldown
    }

    /// whether holding the key runs the action again at the keyboard repeat rate
    pub fn repeats(&self) -> bool {
        self.options.repeat
    }

    /// optional alternate action selected by holding this key
    pub fn hold(&self) -> Option<&BindingHold> {
        self.options.hold.as_deref()
    }

    /// action paired with the consumed release of a keyboard press
    pub fn release(&self) -> Option<&BindingAction> {
        self.options.release.as_deref()
    }

    pub fn on_release(&self) -> bool {
        self.options.on_release
    }

    pub fn description(&self) -> Option<&BindingDescription> {
        self.options.description.as_ref()
    }

    /// section heading for this binding in the bindings overlay
    pub fn category(&self) -> Option<&str> {
        self.options.category.as_deref()
    }

    pub fn show_in_overlay(&self) -> bool {
        self.options.show_in_overlay
    }
}

/// whether any of these bindings names the power key, whatever its modifiers
/// or its position in a sequence
pub(crate) fn binds_power_key(bindings: &[Binding]) -> bool {
    bindings.iter().any(|binding| {
        binding.sequence.iter().any(|trigger| match trigger {
            BindingTrigger::Key(key) => key.parts().1 == keysyms::KEY_XF86PowerOff,
            // XKB keycodes are evdev codes plus 8; KEY_POWER is evdev 116.
            BindingTrigger::KeyCode(key) => key.code() == 124,
            BindingTrigger::Button(_) | BindingTrigger::Scroll(_) => false,
        })
    })
}

pub(crate) enum DeclaredAction {
    Action(BindingAction),
    Mode(String),
    Actions(Vec<DeclaredAction>),
}

impl DeclaredAction {
    pub(crate) fn contains_noop(&self) -> bool {
        match self {
            Self::Action(action) => action
                .members()
                .iter()
                .any(|action| matches!(action, BindingAction::Noop)),
            Self::Actions(actions) => actions.iter().any(Self::contains_noop),
            Self::Mode(_) => false,
        }
    }

    pub(crate) fn resolve(
        self,
        mode: &impl Fn(&str) -> Result<BindingModeIndex, String>,
    ) -> Result<BindingAction, String> {
        match self {
            Self::Action(action) => Ok(action),
            Self::Mode(name) => Ok(BindingAction::SetMode(mode(&name)?)),
            Self::Actions(actions) => actions
                .into_iter()
                .map(|action| action.resolve(mode))
                .collect::<Result<Vec<_>, _>>()
                .map(|actions| BindingAction::Actions(actions.into())),
        }
    }
}

pub(crate) struct BindOptions {
    pub(crate) action: DeclaredAction,
    hold: Option<Box<hold::DeclaredHold>>,
    release: Option<Box<DeclaredAction>>,
    pub(crate) options: BindingOptions,
    pub(crate) all_modes_declared: bool,
}

enum PendingKind {
    Bind(BindOptions),
    Unbind(BindingContext, BindingLayout),
}

/// one declaration after its action has been resolved and validated
struct ResolvedBind {
    action: BindingAction,
    options: BindingOptions,
}

enum PendingTrigger {
    Keys(Vec<KeyTemplate>),
    Pointer(PointerTemplate),
}

impl PendingTrigger {
    fn resolve(
        self,
        mod_key: ModKey,
        layout: BindingLayout,
    ) -> Result<Vec<BindingTrigger>, String> {
        match self {
            Self::Keys(keys) => keys
                .into_iter()
                .map(|key| key.resolve(mod_key, layout))
                .collect::<Result<Vec<_>, _>>(),
            Self::Pointer(pointer) if layout == BindingLayout::LatinFallback => {
                Ok(vec![pointer.resolve(mod_key)?])
            }
            Self::Pointer(_) => Err("layout_dependent requires keysym triggers".to_owned()),
        }
    }
}

struct PendingBinding {
    spec: String,
    trigger: PendingTrigger,
    kind: PendingKind,
    origin: Origin,
}

struct PendingSet {
    name: Option<BindingModeName>,
    /// the latest `sweets.mode` call that opened this set
    origin: Origin,
    pending: Vec<PendingBinding>,
    unmatched: BindingModeUnmatched,
}

/// a shared trigger that a later default-set layer removed or stopped sharing
struct WithdrawnShare {
    layer: usize,
    sequence: Vec<BindingTrigger>,
    context: BindingContext,
}

pub(crate) struct BindingBuilder {
    sets: Vec<PendingSet>,
    active: Option<usize>,
}

impl Default for BindingBuilder {
    fn default() -> Self {
        Self {
            sets: vec![PendingSet {
                name: None,
                origin: Origin::default(),
                pending: Vec::new(),
                unmatched: BindingModeUnmatched::default(),
            }],
            active: None,
        }
    }
}

impl BindingBuilder {
    pub(crate) fn bind(
        &mut self,
        spec: String,
        bind: BindOptions,
        origin: Origin,
    ) -> Result<(), String> {
        let trigger = parse_key_spec(&spec)?;
        self.push(spec, trigger, PendingKind::Bind(bind), origin)
    }

    pub(crate) fn bind_button(
        &mut self,
        spec: String,
        bind: BindOptions,
        origin: Origin,
    ) -> Result<(), String> {
        let trigger = PendingTrigger::Pointer(parse_button(&spec)?);
        self.push(spec, trigger, PendingKind::Bind(bind), origin)
    }

    pub(crate) fn bind_scroll(
        &mut self,
        spec: String,
        bind: BindOptions,
        origin: Origin,
    ) -> Result<(), String> {
        let trigger = PendingTrigger::Pointer(parse_scroll(&spec)?);
        self.push(spec, trigger, PendingKind::Bind(bind), origin)
    }

    /// removes an active binding of any trigger kind
    pub(crate) fn unbind(
        &mut self,
        spec: String,
        context: BindingContext,
        layout: BindingLayout,
        origin: Origin,
    ) -> Result<(), String> {
        let trigger = match classify(&spec) {
            TriggerKind::Key => parse_key_spec(&spec)?,
            TriggerKind::Button => PendingTrigger::Pointer(parse_button(&spec)?),
            TriggerKind::Scroll => PendingTrigger::Pointer(parse_scroll(&spec)?),
        };
        if context == BindingContext::Desktop && matches!(trigger, PendingTrigger::Keys(_)) {
            return Err("unbind context is accepted only for pointer triggers".to_owned());
        }
        self.push(spec, trigger, PendingKind::Unbind(context, layout), origin)
    }

    /// opens one mode body
    pub(crate) fn begin_mode(
        &mut self,
        name: &str,
        unmatched: Option<BindingModeUnmatched>,
        origin: Origin,
    ) -> Result<(), String> {
        if self.active.is_some() {
            return Err("sweets.mode may not be declared inside another mode".to_owned());
        }
        let name = BindingModeName::parse(name)?;
        if let Some(existing) = self
            .sets
            .iter()
            .position(|set| set.name.as_ref() == Some(&name))
        {
            if self.sets[existing].origin.layer == origin.layer {
                return Err(format!(
                    "binding mode `{}` is declared twice in one configuration source",
                    name.as_str()
                ));
            }
            self.sets[existing].origin = origin;
            if let Some(unmatched) = unmatched {
                self.sets[existing].unmatched = unmatched;
            }
            self.active = Some(existing);
            return Ok(());
        }
        if self.sets.len() > BINDING_MODE_LIMIT {
            return Err(format!("binding mode count exceeds {BINDING_MODE_LIMIT}"));
        }
        self.sets.push(PendingSet {
            name: Some(name),
            origin,
            pending: Vec::new(),
            unmatched: unmatched.unwrap_or_default(),
        });
        self.active = Some(self.sets.len() - 1);
        Ok(())
    }

    /// closes running mode body, whether or not it declared successfully
    pub(crate) fn end_mode(&mut self) {
        self.active = None;
    }

    fn push(
        &mut self,
        spec: String,
        trigger: PendingTrigger,
        kind: PendingKind,
        origin: Origin,
    ) -> Result<(), String> {
        if self.active.is_some()
            && matches!(&kind, PendingKind::Bind(bind) if bind.all_modes_declared)
        {
            return Err(
                "binding option all_modes may only be declared in the default set".to_owned(),
            );
        }
        let set = &mut self.sets[self.active.unwrap_or(0)];
        if set.pending.len() == BINDING_LIMIT {
            return Err(format!("binding count exceeds {BINDING_LIMIT}"));
        }
        set.pending.push(PendingBinding {
            spec,
            trigger,
            kind,
            origin,
        });
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.active = None;
    }

    pub(crate) fn finish(
        self,
        mod_key: ModKey,
    ) -> Result<(Vec<Binding>, Vec<BindingModeSet>), (Origin, String)> {
        let names = self
            .sets
            .iter()
            .filter_map(|set| set.name.clone())
            .collect::<Vec<_>>();
        let mut sets = self.sets;
        let (default, withdrawn) =
            build_set(sets.remove(0).pending, mod_key, &names, None, &[], &[])?;
        let shared = default
            .iter()
            .filter(|(binding, _)| binding.options.all_modes)
            .cloned()
            .collect::<Vec<_>>();
        let modes = sets
            .into_iter()
            .map(|set| {
                // only the default set carries no name, and it was removed
                let name = set.name.clone().unwrap_or_else(|| {
                    debug_assert!(false, "a mode set always carries its declared name");
                    BindingModeName::parse("mode").unwrap_or_else(|_| {
                        unreachable!("the fallback mode name is a valid identifier")
                    })
                });
                let (bindings, _) = build_set(
                    set.pending,
                    mod_key,
                    &names,
                    Some((&name, &set.origin)),
                    &shared,
                    &withdrawn,
                )?;
                Ok(BindingModeSet::new(
                    name,
                    without_origins(bindings),
                    set.unmatched,
                ))
            })
            .collect::<Result<Vec<_>, (Origin, String)>>()?;
        Ok((without_origins(default), modes))
    }
}

/// a resolved binding and its declaration, absent for a built-in emergency one
type PlacedBinding = (Binding, Option<Origin>);

fn without_origins(bindings: Vec<PlacedBinding>) -> Vec<Binding> {
    bindings.into_iter().map(|(binding, _)| binding).collect()
}

fn build_set(
    pending: Vec<PendingBinding>,
    mod_key: ModKey,
    names: &[BindingModeName],
    owner: Option<(&BindingModeName, &Origin)>,
    shared: &[PlacedBinding],
    withdrawn: &[WithdrawnShare],
) -> Result<(Vec<PlacedBinding>, Vec<WithdrawnShare>), (Origin, String)> {
    let owner_name = owner.map(|(name, _)| name);
    let mut bindings = emergency_bindings(mod_key)
        .into_iter()
        .map(|binding| (binding, None))
        .collect::<Vec<PlacedBinding>>();
    for (binding, origin) in shared {
        if let Some(index) = bindings.iter().position(|(existing, _)| {
            existing.sequence() == binding.sequence() && existing.context() == binding.context()
        }) {
            bindings[index] = (binding.clone(), origin.clone());
        } else {
            bindings.push((binding.clone(), origin.clone()));
        }
    }
    let mut newly_withdrawn = Vec::new();
    let mut mentioned = HashSet::new();
    let mut layer = 0;
    let mut leaves_mode = false;
    for pending in pending {
        let origin = pending.origin;
        if origin.layer != layer {
            mentioned.clear();
            layer = origin.layer;
        }
        let refuse = |error: String| (origin.clone(), error);
        let declaration = match owner_name {
            Some(mode) => format!(
                "binding mode `{}` binding `{}`",
                mode.as_str(),
                pending.spec
            ),
            None => format!("binding `{}`", pending.spec),
        };
        let layout = match &pending.kind {
            PendingKind::Bind(bind) => bind.options.layout,
            PendingKind::Unbind(_, layout) => *layout,
        };
        let sequence = pending
            .trigger
            .resolve(mod_key, layout)
            .map_err(|error| refuse(format!("{declaration}: {error}")))?;
        let context = match &pending.kind {
            PendingKind::Bind(bind) => bind.options.context,
            PendingKind::Unbind(context, _) => *context,
        };
        if !mentioned.insert((sequence.clone(), context)) {
            return Err(refuse(format!("{declaration} is a duplicate")));
        }

        let resolved = match pending.kind {
            PendingKind::Unbind(..) => None,
            PendingKind::Bind(mut bind) => {
                if let Some(hold) = bind.hold {
                    let action = resolve_action(&declaration, hold.action, names, owner_name)
                        .map_err(refuse)?;
                    bind.options.hold = Some(Arc::new(BindingHold {
                        after: hold.after,
                        action,
                    }));
                }
                if let Some(release) = bind.release {
                    let action = resolve_action(&declaration, *release, names, owner_name)
                        .map_err(refuse)?;
                    bind.options.release = Some(Arc::new(action));
                }
                let action =
                    resolve_action(&declaration, bind.action, names, owner_name).map_err(refuse)?;
                if bind.options.all_modes
                    && std::iter::once(&action)
                        .chain(bind.options.hold.iter().map(|hold| hold.action()))
                        .chain(bind.options.release.as_deref())
                        .flat_map(BindingAction::members).any(|action| {
                        matches!(action, BindingAction::SetMode(index) if !index.is_default())
                    })
                {
                    return Err(refuse(format!(
                        "{declaration} may not use all_modes to enter a named mode"
                    )));
                }
                leaves_mode |= std::iter::once(&action)
                    .chain(bind.options.hold.iter().map(|hold| hold.action()))
                    .chain(bind.options.release.as_deref())
                    .any(|action| {
                        action
                            .members()
                            .contains(&BindingAction::SetMode(BindingModeIndex::DEFAULT))
                    });
                let resolved = ResolvedBind {
                    action,
                    options: bind.options,
                };
                validate(&declaration, &resolved, &sequence).map_err(refuse)?;
                Some(resolved)
            }
        };

        let existing = bindings.iter().position(|(binding, _)| {
            binding.sequence() == sequence && binding.context() == context
        });
        if existing.is_some_and(|index| bindings[index].0.options.all_modes)
            && !resolved.as_ref().is_some_and(|bind| bind.options.all_modes)
        {
            newly_withdrawn.push(WithdrawnShare {
                layer: origin.layer,
                sequence: sequence.clone(),
                context,
            });
        }
        match (resolved, existing) {
            (Some(bind), Some(existing)) => {
                bindings[existing] = (Binding::from_sequence(sequence, bind), Some(origin));
            }
            (Some(bind), None) if bindings.len() < BINDING_LIMIT => {
                if bindings
                    .iter()
                    .any(|(binding, _)| sequences_are_ambiguous(binding.sequence(), &sequence))
                {
                    return Err(refuse(format!(
                        "{declaration} is an ambiguous key-sequence prefix"
                    )));
                }
                bindings.push((Binding::from_sequence(sequence, bind), Some(origin)));
            }
            (Some(_), None) => {
                return Err(refuse(format!("binding count exceeds {BINDING_LIMIT}")));
            }
            (None, Some(existing)) => {
                // `existing` has the same position-derived invariant
                bindings.swap_remove(existing);
            }
            // the trigger was shared when this layer opted out of it
            (None, None)
                if withdrawn.iter().any(|share| {
                    share.layer > origin.layer
                        && share.sequence == sequence
                        && share.context == context
                }) => {}
            (None, None) => {
                return Err(refuse(format!(
                    "cannot unbind inactive trigger `{}`",
                    pending.spec
                )));
            }
        }
    }
    let set_name = owner_name.map_or("default", BindingModeName::as_str);
    let set_origin = || owner.map_or_else(Origin::default, |(_, origin)| origin.clone());
    for (index, (binding, origin)) in bindings.iter().enumerate() {
        if let Some((_, other)) = bindings[index + 1..]
            .iter()
            .find(|(other, _)| sequences_are_ambiguous(binding.sequence(), other.sequence()))
        {
            // the mode and a shared binding may each be fine without the other
            let involved = [
                origin.as_ref(),
                other.as_ref(),
                owner.map(|(_, origin)| origin),
            ];
            return Err((
                Origin::latest(involved.into_iter().flatten()),
                format!(
                    "binding mode `{set_name}` has an ambiguous key-sequence prefix after shared bindings"
                ),
            ));
        }
    }
    if bindings.len() > BINDING_LIMIT {
        return Err((
            set_origin(),
            format!(
                "binding mode `{set_name}` exceeds the {BINDING_LIMIT}-binding limit after shared bindings"
            ),
        ));
    }
    if owner.is_some()
        && !(leaves_mode
            && bindings.iter().any(|(binding, _)| {
                std::iter::once(binding.action())
                    .chain(binding.hold().map(BindingHold::action))
                    .chain(binding.release())
                    .any(|action| {
                        action
                            .members()
                            .contains(&BindingAction::SetMode(BindingModeIndex::DEFAULT))
                    })
            }))
    {
        return Err((
            set_origin(),
            format!(
                "binding mode `{set_name}` declares no binding returning to `{DEFAULT_BINDING_MODE}`, \
                 so it could only be left by reloading or locking the session"
            ),
        ));
    }
    for (index, (binding, origin)) in bindings.iter().enumerate() {
        if !binding.allows_extra_modifiers() {
            continue;
        }
        if let Some((_, other)) = bindings[index + 1..].iter().find(|(other, _)| {
            other.allows_extra_modifiers()
                && match (binding.sequence(), other.sequence()) {
                    ([BindingTrigger::Key(left)], [BindingTrigger::Key(right)]) => {
                        left.keysym() == right.keysym() && left.layout() == right.layout()
                    }
                    ([BindingTrigger::KeyCode(left)], [BindingTrigger::KeyCode(right)]) => {
                        left.code() == right.code()
                    }
                    _ => false,
                }
        }) {
            return Err((
                Origin::latest(origin.iter().chain(other)),
                format!("binding mode `{set_name}` has overlapping allow_extra_modifiers bindings"),
            ));
        }
    }
    Ok((bindings, newly_withdrawn))
}

fn resolve_action(
    declaration: &str,
    action: DeclaredAction,
    names: &[BindingModeName],
    owner: Option<&BindingModeName>,
) -> Result<BindingAction, String> {
    action.resolve(&|target| {
        if target.eq_ignore_ascii_case(DEFAULT_BINDING_MODE) {
            return Ok(BindingModeIndex::DEFAULT);
        }
        if owner.is_some() {
            return Err(format!(
                "{declaration} may only name `{DEFAULT_BINDING_MODE}` because binding modes \
                 are entered from the default set and left back to it"
            ));
        }
        let position = names
            .iter()
            .position(|name| name.as_str() == target)
            .ok_or_else(|| format!("{declaration} names undeclared binding mode `{target}`"))?;
        Ok(BindingModeIndex::from_position(position))
    })
}

fn parse_key_spec(spec: &str) -> Result<PendingTrigger, String> {
    match classify(spec) {
        TriggerKind::Key => Ok(PendingTrigger::Keys(parse_sequence(spec)?)),
        TriggerKind::Button => Err("a mouse button is bound with sweets.bind_mouse".to_owned()),
        TriggerKind::Scroll => {
            Err("a scroll direction is bound with sweets.bind_scroll".to_owned())
        }
    }
}

fn validate(
    declaration: &str,
    bind: &ResolvedBind,
    sequence: &[BindingTrigger],
) -> Result<(), String> {
    if bind.action.requires_button() && !matches!(sequence, [BindingTrigger::Button(_)]) {
        return Err(format!(
            "{declaration} may not use an interactive pointer action \
             because it ends when the mouse button holding it is released"
        ));
    }
    let options = &bind.options;
    if let Some(release) = &options.release {
        if !matches!(
            sequence,
            [BindingTrigger::Key(_) | BindingTrigger::KeyCode(_)]
        ) || options.on_release
            || options.hold.is_some()
        {
            return Err(format!(
                "{declaration}: release requires a single keyboard press binding without hold or on = \"release\""
            ));
        }
        if release.requires_button() {
            return Err(format!(
                "{declaration}: release cannot start an interactive pointer action"
            ));
        }
        if options.allow_when_locked && !matches!(release.as_ref(), BindingAction::Spawn(_)) {
            return Err(format!(
                "{declaration}: release must be spawn with allow_when_locked"
            ));
        }
    }
    if let Some(hold) = &options.hold {
        if !matches!(
            sequence,
            [BindingTrigger::Key(_) | BindingTrigger::KeyCode(_)]
        ) || options.repeat
            || options.on_release
            || options.allow_when_locked
        {
            return Err(format!(
                "{declaration}: hold requires a single keyboard press binding without repeating, on = \"release\", or allow_when_locked"
            ));
        }
        if hold.action.requires_button() {
            return Err(format!(
                "{declaration}: hold cannot start an interactive pointer action"
            ));
        }
    }
    if options.allow_extra_modifiers {
        if !matches!(
            sequence,
            [BindingTrigger::Key(_) | BindingTrigger::KeyCode(_)]
        ) {
            return Err(format!(
                "{declaration} may set allow_extra_modifiers only on a single keyboard trigger"
            ));
        }
        if options.on_release {
            return Err(format!(
                "{declaration} may not combine allow_extra_modifiers with on = \"release\""
            ));
        }
    }
    if bind
        .action
        .members()
        .iter()
        .any(|action| matches!(action, BindingAction::Noop))
        && (options.on_release
            || sequence.iter().any(|trigger| {
                !matches!(trigger, BindingTrigger::Key(_) | BindingTrigger::KeyCode(_))
            }))
    {
        return Err(format!(
            "{declaration}: noop requires a press-triggered keyboard binding"
        ));
    }
    if options.on_release {
        if !options.allow_inhibiting {
            return Err(format!(
                "{declaration} may not combine on = \"release\" with allow_inhibiting = false because release bindings forward both key edges to the client"
            ));
        }
        if !matches!(
            sequence,
            [BindingTrigger::Key(_) | BindingTrigger::KeyCode(_)]
        ) {
            return Err(format!(
                "{declaration} may not set on = \"release\" because it requires one key, not a sequence or pointer trigger"
            ));
        }
        if options.repeat {
            return Err(format!(
                "{declaration} may not combine on = \"release\" with repeating"
            ));
        }
    }
    if options.allow_when_locked {
        if !matches!(bind.action, BindingAction::Spawn(_)) {
            return Err(format!(
                "{declaration} may not set allow_when_locked \
                 because only a spawn binding may run while the session is locked"
            ));
        }
        if sequence.len() != 1 {
            return Err(format!(
                "{declaration} may not set allow_when_locked \
                 because a key sequence cannot run while the session is locked"
            ));
        }
    }
    if options.cooldown.is_set() && bind.action.requires_button() {
        return Err(format!(
            "{declaration} may not set a cooldown \
             because an interactive pointer action lasts until its button is released"
        ));
    }
    if options.repeat {
        if bind
            .action
            .members()
            .contains(&BindingAction::Quit(QuitMode::CloseWindows))
        {
            return Err(format!(
                "{declaration} may not repeat close_windows because quitting after the wait requires another press"
            ));
        }
        let refusal = match sequence {
            [BindingTrigger::Key(_) | BindingTrigger::KeyCode(_)] => None,
            [BindingTrigger::Button(_)] => {
                Some("a held mouse button starts a grab or a click, never a repeated action")
            }
            [BindingTrigger::Scroll(_)] => Some("a scroll binding already runs once per detent"),
            _ => Some("only the last key of a sequence is held, so a sequence cannot repeat"),
        };
        if let Some(refusal) = refusal {
            return Err(format!(
                "{declaration} may not set repeating because {refusal}"
            ));
        }
    }
    Ok(())
}

fn sequences_are_ambiguous(left: &[BindingTrigger], right: &[BindingTrigger]) -> bool {
    left.len() < right.len() && right.starts_with(left)
        || right.len() < left.len() && left.starts_with(right)
}

#[cfg(test)]
mod paired_release_tests {
    #[test]
    fn paired_release_rejects_conflicting_triggers_and_lock_authority() {
        for declaration in [
            r#"sweets.bind_mouse("BTN_SIDE","close",{release={action="close"}})"#,
            r#"sweets.bind("F8 F9","close",{release={action="close"}})"#,
            r#"sweets.bind("F9","close",{on="release",release={action="close"}})"#,
            r#"sweets.bind("F9","close",{hold={after=100,action="close"},release={action="close"}})"#,
            r#"sweets.bind("F9","close",{release={action="move_window"}})"#,
            r#"sweets.bind("F9","spawn",{"true"},{allow_when_locked=true,release={action="close"}})"#,
            r#"sweets.bind("F9","close",{release={action="close",typo=true}})"#,
        ] {
            assert!(
                crate::load_source("test.lua", declaration.as_bytes()).is_err(),
                "{declaration}"
            );
        }
        let spawn = br#"sweets.bind("F9","spawn",{"true"},{allow_when_locked=true,release={action="spawn",argument={"true"}}})"#;
        assert!(crate::load_source("test.lua", spawn).is_ok());
    }
}

#[cfg(test)]
mod extra_modifier_tests {
    use std::path::Path;

    fn load(source: &str) -> Result<crate::Config, String> {
        crate::load_source(Path::new("/test/extra-modifiers.lua"), source.as_bytes())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn rejects_overlapping_permissive_bindings_after_mod_resolution() {
        let error = load(
            r#"
                sweets.bind("XF86AudioMute", "close", { allow_extra_modifiers = true })
                sweets.bind("Shift+XF86AudioMute", "reload", { allow_extra_modifiers = true })
            "#,
        )
        .expect_err("any two permissive chords for one key overlap");
        assert!(
            error.contains("overlapping allow_extra_modifiers"),
            "{error}"
        );
    }

    #[test]
    fn permits_exact_override_of_permissive_binding() {
        load(
            r#"
                sweets.bind("XF86AudioMute", "close", { allow_extra_modifiers = true })
                sweets.bind("Shift+XF86AudioMute", "reload")
            "#,
        )
        .expect("exact chord overrides a permissive chord");
    }

    #[test]
    fn rejects_sequences_and_release_edges() {
        for source in [
            r#"sweets.bind("F8 F9", "close", { allow_extra_modifiers = true })"#,
            r#"sweets.bind("F8", "close", { allow_extra_modifiers = true, on = "release" })"#,
        ] {
            assert!(load(source).is_err(), "accepted {source}");
        }
    }
}

#[cfg(test)]
mod action_list_tests {
    use std::path::Path;

    use super::BindingAction;

    #[test]
    fn workspace_swap_output_actions_parse_in_both_direction_forms() {
        let config = load(
            r#"
                sweets.bind("MOD+F1", "workspace_swap_output_left")
                sweets.bind("MOD+F2", "workspace_swap_output_right")
                sweets.bind("MOD+F3", "workspace_swap_output_up")
                sweets.bind("MOD+F4", "workspace_swap_output_down")
                sweets.bind("MOD+F5", "workspace_swap_output_next")
                sweets.bind("MOD+F6", "workspace_swap_output_prev")
            "#,
        )
        .expect("swap actions");
        let names = config
            .bindings()
            .iter()
            .map(|binding| binding.action().name())
            .filter(|name| name.starts_with("workspace_swap_output_"))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "workspace_swap_output_left",
                "workspace_swap_output_right",
                "workspace_swap_output_up",
                "workspace_swap_output_down",
                "workspace_swap_output_next",
                "workspace_swap_output_prev",
            ]
        );
    }

    fn load(source: &str) -> Result<crate::Config, String> {
        crate::load_source(Path::new("/test/actions.lua"), source.as_bytes())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn every_discrete_trigger_accepts_the_same_ordered_action_list() {
        let config = load(
            r#"
                sweets.bind("MOD+Alt+F", { { "toggle_floating" }, { "center_window" } },
                    { description = "Float and centre" })
                sweets.bind_mouse("MOD+BTN_MIDDLE", { { "toggle_floating" }, { "center_window" } })
                sweets.bind_scroll("MOD+ScrollDown", { { "toggle_floating" }, { "center_window" } },
                    { cooldown = 150 })
                sweets.hot_corner("top-left", { { "special_toggle", "music" }, { "layout", "grid" } },
                    { size = 12 })
                sweets.gesture({ fingers = 4, direction = "up",
                    action = { { "toggle_floating" }, { "center_window" } } })
                sweets.mode("launch", function()
                    sweets.bind("Escape", { { "close" }, { "mode", "default" } })
                end)
                sweets.bind("MOD+L", "mode", "launch")
            "#,
        )
        .expect("bounded lists on every discrete trigger");
        let lists = config
            .bindings()
            .iter()
            .filter(|binding| matches!(binding.action(), BindingAction::Actions(_)))
            .collect::<Vec<_>>();
        assert_eq!(lists.len(), 3);
        assert_eq!(lists[0].action().name(), "actions");
        assert_eq!(
            lists[0]
                .action()
                .argument_text(config.binding_modes())
                .as_deref(),
            Some("toggle_floating → center_window")
        );
        assert_eq!(config.special_names()[0].as_str(), "music");
        assert_eq!(
            config.hot_corners().declarations()[0]
                .action()
                .members()
                .len(),
            2
        );
        assert_eq!(
            config.gestures().bindings()[0].action().clone(),
            crate::GestureAction::Discrete(lists[0].action().clone())
        );
        assert!(config.binding_modes()[0].bindings().iter().any(|binding|
            matches!(binding.action(), BindingAction::Actions(actions)
                if matches!(actions.last(), Some(BindingAction::SetMode(index)) if index.is_default()))));
    }

    #[test]
    fn noop_cannot_enter_a_trigger_that_forwards_or_focuses_input() {
        for action in [r#""noop""#, r#"{ { "noop" }, { "close" } }"#] {
            for source in [
                format!(r#"sweets.bind("F7", {action}, {{ on = "release" }})"#),
                format!(r#"sweets.bind_mouse("BTN_MIDDLE", {action})"#),
                format!(r#"sweets.bind_scroll("ScrollDown", {action})"#),
                format!(r#"sweets.hot_corner("top-left", {action})"#),
                format!(
                    r#"sweets.gesture({{ fingers = 4, direction = "up", action = {action} }})"#
                ),
            ] {
                let error = load(&source).expect_err("noop must remain keyboard-only");
                assert!(
                    error.contains("noop requires a press-triggered keyboard binding"),
                    "{source}: {error}"
                );
            }
            assert!(
                load(&format!(
                    r#"sweets.bind("F7", {action}, {{ allow_when_locked = true }})"#
                ))
                .is_err()
            );
            assert!(load(&format!(r#"sweets.bind("F7", {action})"#)).is_ok());
        }
    }

    #[test]
    fn pan_strip_requires_a_single_held_mouse_button() {
        assert!(load(r#"sweets.bind_mouse("MOD+BTN_MIDDLE", "pan_strip")"#).is_ok());
        for source in [
            r#"sweets.bind("MOD+F1", "pan_strip")"#,
            r#"sweets.bind_scroll("ScrollDown", "pan_strip")"#,
            r#"sweets.bind_mouse("BTN_MIDDLE", "pan_strip", { cooldown = 50 })"#,
            r#"sweets.bind_mouse("BTN_MIDDLE", "pan_strip", { allow_when_locked = true })"#,
            r#"sweets.bind_mouse("BTN_MIDDLE", { { "pan_strip" } })"#,
            r#"sweets.hot_corner("top-left", "pan_strip")"#,
            r#"sweets.gesture({ fingers = 4, direction = "up", action = "pan_strip" })"#,
        ] {
            assert!(load(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn list_shape_member_policy_and_lock_boundary_are_validated() {
        let invalid = [
            r#"sweets.bind("MOD+F1", {})"#,
            r#"sweets.bind("MOD+F1", { "close" })"#,
            r#"sweets.bind("MOD+F1", { { "close" }, extra = true })"#,
            r#"sweets.bind("MOD+F1", { { "close" }, [3] = { "close" } })"#,
            r#"sweets.bind("MOD+F1", { { { "close" } } })"#,
            r#"sweets.bind("MOD+F1", { { "move_window" } })"#,
            r#"sweets.bind_mouse("MOD+BTN_MIDDLE", { { "resize_window" } })"#,
            r#"sweets.bind("MOD+F1", { { "quit" }, { "close" } })"#,
            r#"sweets.bind("MOD+F1", { { "mode", "default" }, { "close" } })"#,
            r#"sweets.bind("MOD+F1", { { "spawn", { "true" } } }, { allow_when_locked = true })"#,
            r#"sweets.bind("MOD+F1", { { "special_toggle", "notes" } }, { spawn = { "foot" } })"#,
            r#"sweets.bind("MOD+F1", { { "special_toggle", "notes", { spawn = { "foot" } } } })"#,
            r#"sweets.hot_corner("top-left", { { "close" } }, { size = 8 }, {})"#,
            r#"sweets.gesture({ fingers = 4, direction = "up", action = { { "close" } }, argument = 1 })"#,
        ];
        for source in invalid {
            assert!(load(source).is_err(), "accepted {source}");
        }
        let nine = format!(
            "sweets.bind(\"MOD+F1\", {{ {} }})",
            ["{ \"close\" }"; 9].join(", ")
        );
        assert!(load(&nine).is_err());
    }

    #[test]
    fn action_list_equality_and_mode_policy_include_every_member() {
        let source = |second: &str| {
            format!("sweets.bind(\"MOD+F1\", {{ {{ \"toggle_floating\" }}, {{ \"{second}\" }} }})")
        };
        let first = load(&source("center_window")).expect("first");
        let same = load(&source("center_window")).expect("same");
        let different = load(&source("toggle_pin")).expect("different");
        assert_eq!(first.bindings(), same.bindings());
        assert_ne!(first.bindings(), different.bindings());

        let all_modes = r#"
            sweets.mode("launch", function() sweets.bind("Escape", "mode", "default") end)
            sweets.bind("MOD+L", { { "close" }, { "mode", "launch" } }, { all_modes = true })
        "#;
        assert!(load(all_modes).is_err());
    }
}

#[cfg(test)]
mod resize_tests {
    use std::path::Path;

    use super::{BindingAction, ResizeCorner, ResizeMode};

    #[test]
    fn resize_corner_and_aspect_reach_the_typed_binding_and_description() {
        let source = r#"
            sweets.bind_mouse("MOD+BTN_MIDDLE", "resize_window", "top_left")
            sweets.bind_mouse("MOD+BTN_SIDE", "resize_window",
                { corner = "bottom_right", keep_aspect = true },
                { description = "Resize southeast" })
            sweets.bind_mouse("MOD+BTN_EXTRA", "resize_window", { description = "Automatic" })
        "#;
        let config = crate::load_source(Path::new("/test/resize.lua"), source.as_bytes())
            .expect("valid resize bindings");
        let actions = config
            .bindings()
            .iter()
            .filter_map(|binding| match binding.action() {
                BindingAction::ResizeWindow { keep_aspect, mode } => Some((
                    *keep_aspect,
                    *mode,
                    binding.action().argument_text(config.binding_modes()),
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(actions.contains(&(
            false,
            ResizeMode::Corner(ResizeCorner::TopLeft),
            Some("top_left".to_owned())
        )));
        assert!(actions.contains(&(
            true,
            ResizeMode::Corner(ResizeCorner::BottomRight),
            Some("bottom_right, keep_aspect".to_owned())
        )));
        assert!(actions.contains(&(false, ResizeMode::default(), None)));
    }

    #[test]
    fn resize_corner_rejects_unknown_names_and_fields() {
        for argument in [
            r#""center""#,
            r#"{ corner = "north_west" }"#,
            r#"{ corner = "top_left", keep_aspect = "yes" }"#,
            r#"{ corner = "top_left", warp = true }"#,
            r#"{ mode = "diagonal" }"#,
            r#"{ mode = true }"#,
            r#"{ mode = "horizontal", corner = "top_left" }"#,
            r#"{ mode = "directional", corner = "automatic" }"#,
            r#"{ mode = "vertical", keep_aspect = "yes" }"#,
            r#"{ mode = "horizontal", warp = true }"#,
        ] {
            let source =
                format!("sweets.bind_mouse(\"MOD+BTN_MIDDLE\", \"resize_window\", {argument})");
            assert!(
                crate::load_source(Path::new("/test/resize-invalid.lua"), source.as_bytes())
                    .is_err(),
                "accepted {argument}"
            );
        }
    }

    #[test]
    fn resize_modes_accept_shorthand_and_tables_without_losing_binding_options() {
        for (name, mode) in [
            ("horizontal", ResizeMode::Horizontal),
            ("vertical", ResizeMode::Vertical),
            ("directional", ResizeMode::Directional),
        ] {
            let source = format!(
                r#"
            sweets.bind_mouse("MOD+BTN_SIDE", "resize_window", "{name}")
            sweets.bind_mouse("MOD+BTN_EXTRA", "resize_window",
                {{ mode = "{name}", keep_aspect = true }},
                {{ description = "Constrained resize" }})
        "#
            );
            let config = crate::load_source(Path::new("/test/resize-modes.lua"), source.as_bytes())
                .expect("valid resize modes");
            for keep_aspect in [false, true] {
                let action = BindingAction::ResizeWindow { mode, keep_aspect };
                let binding = config
                    .bindings()
                    .iter()
                    .find(|binding| binding.action() == &action)
                    .expect("mode survives parsing");
                assert_eq!(
                    binding.description().map(|text| text.as_str()),
                    keep_aspect.then_some("Constrained resize")
                );
                let text = if keep_aspect {
                    format!("{name}, keep_aspect")
                } else {
                    name.to_owned()
                };
                assert_eq!(action.argument_text(config.binding_modes()), Some(text));
            }
        }
    }
}
