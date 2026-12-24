use std::sync::Arc;

use crate::{
    AnimationsConfig, Binding, BindingAction, BindingModeIndex, BindingModeSet,
    BindingsOverlayConfig, BlurConfig, BorderConfig, CursorConfig, DirectCommand,
    EnvironmentVariable, GapsConfig, GestureConfig, HotCornerConfig, InputConfig, LayerAppearance,
    LayerIdentity, LayerRule, LayoutStylesConfig, ModKey, ModeIndicatorConfig, MonitorRule,
    NotifyConfig, OpeningPolicy, PointerConfig, RecentWindowsConfig, RuleResolutionError,
    ScrollingConfig, ShadowConfig, SnapConfig, SpecialConfig, SpecialName, SwitchBinding,
    ViewAppearance, ViewIdentity, WindowConfig, WindowRule, WorkspaceRule,
    binding::emergency::emergency_bindings, resolve_layer_appearance, resolve_view_appearance,
    rule::resolve_opening_policy,
};

/// maximum numbered workspace supported by Sweets actions and protocols
pub const WORKSPACE_COUNT_MAX: u8 = 10;

/// usable workspace count when configuration does not override it.
pub const DEFAULT_WORKSPACE_COUNT: u8 = WORKSPACE_COUNT_MAX;

/// fully validated configuration owned independently of the Lua VM
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    general: GeneralConfig,
    native: NativeRenderConfig,
    xwayland: XWaylandConfig,
    layout: LayoutConfig,
    layout_styles: LayoutStylesConfig,
    gaps: GapsConfig,
    border: BorderConfig,
    blur: BlurConfig,
    shadow: ShadowConfig,
    animations: AnimationsConfig,
    animation_shaders: crate::AnimationShaders,
    window: WindowConfig,
    notify: NotifyConfig,
    mode_indicator: ModeIndicatorConfig,
    bindings_overlay: BindingsOverlayConfig,
    recent_windows: RecentWindowsConfig,
    overview: crate::OverviewConfig,
    special: SpecialConfig,
    scratchpads: Vec<crate::ScratchpadConfig>,
    scrolling: ScrollingConfig,
    tabs: crate::TabsConfig,
    cursor: CursorConfig,
    pointer: PointerConfig,
    keyboard: KeyboardConfig,
    input: InputConfig,
    gestures: GestureConfig,
    hot_corners: HotCornerConfig,
    bindings: Vec<Binding>,
    binding_modes: Arc<[BindingModeSet]>,
    switch_bindings: Arc<[SwitchBinding]>,
    environment: Arc<[EnvironmentVariable]>,
    startup_commands: Arc<[DirectCommand]>,
    monitor_rules: Arc<[MonitorRule]>,
    workspace_rules: Arc<[WorkspaceRule]>,
    window_rules: Arc<[WindowRule]>,
    layer_rules: Arc<[LayerRule]>,
    permissions: crate::PermissionPolicy,
    window_rule_deprecation: WindowRuleDeprecation,
}

/// deprecated Lua window-rule entry points used while loading one configuration.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowRuleDeprecation {
    rule: bool,
    appearance_rule: bool,
}

impl WindowRuleDeprecation {
    /// one bounded migration summary, or `None` when only the canonical API was used.
    pub const fn summary(self) -> Option<&'static str> {
        match (self.rule, self.appearance_rule) {
            (false, false) => None,
            (true, false) => Some("sweets.rule is deprecated; use sweets.window_rule"),
            (false, true) => Some("sweets.appearance_rule is deprecated; use sweets.window_rule"),
            (true, true) => Some(
                "sweets.rule and sweets.appearance_rule are deprecated; use sweets.window_rule",
            ),
        }
    }
}

impl Config {
    /// general visual and compositor-wide settings
    pub fn general(&self) -> &GeneralConfig {
        &self.general
    }

    /// native DRM plane preferences
    pub fn native(&self) -> NativeRenderConfig {
        self.native
    }

    /// rootless XWayland startup and output policy
    pub fn xwayland(&self) -> &XWaylandConfig {
        &self.xwayland
    }

    /// initial layout settings
    pub fn layout(&self) -> &LayoutConfig {
        &self.layout
    }

    /// partial appearance overrides selected by the active workspace layout.
    pub fn layout_styles(&self) -> LayoutStylesConfig {
        self.layout_styles
    }

    /// tiled-window gap policy
    pub fn gaps(&self) -> &GapsConfig {
        &self.gaps
    }

    /// compositor-side window border policy
    pub fn border(&self) -> &BorderConfig {
        &self.border
    }

    /// global backdrop-blur policy.
    pub fn blur(&self) -> BlurConfig {
        self.blur
    }

    /// global drop-shadow policy
    pub fn shadow(&self) -> ShadowConfig {
        self.shadow
    }

    /// typed animation policy. Slice 1 has no runtime presentation consumer
    pub fn animations(&self) -> AnimationsConfig {
        self.animations
    }

    /// user shader sources for the families whose type is `shader`
    pub fn animation_shaders(&self) -> &crate::AnimationShaders {
        &self.animation_shaders
    }

    /// managed-window compositor appearance.
    pub fn window(&self) -> WindowConfig {
        self.window
    }

    /// configuration-error bar appearance.
    pub fn notify(&self) -> &NotifyConfig {
        &self.notify
    }

    /// appearance of the compositor-owned binding-mode indicator
    pub fn mode_indicator(&self) -> &ModeIndicatorConfig {
        &self.mode_indicator
    }

    /// appearance of the overlay listing the active bindings
    pub fn bindings_overlay(&self) -> &BindingsOverlayConfig {
        &self.bindings_overlay
    }

    /// Appearance and density of the live workspace grid.
    pub fn overview(&self) -> crate::OverviewConfig {
        self.overview
    }

    pub(crate) fn overview_mut(&mut self) -> &mut crate::OverviewConfig {
        &mut self.overview
    }

    /// behavior and appearance of the recent-windows switcher
    pub fn recent_windows(&self) -> &RecentWindowsConfig {
        &self.recent_windows
    }

    /// named floating tools in their accepted declaration order
    pub fn scratchpads(&self) -> &[crate::ScratchpadConfig] {
        &self.scratchpads
    }

    /// private special-workspace overlay visuals
    pub fn special(&self) -> SpecialConfig {
        self.special
    }

    /// compositor-owned tab indicator policy
    pub fn tabs(&self) -> crate::TabsConfig {
        self.tabs.clone()
    }

    /// scrolling-layout policy
    pub fn scrolling(&self) -> ScrollingConfig {
        self.scrolling
    }

    /// compositor-owned cursor theme and logical size
    pub fn cursor(&self) -> &CursorConfig {
        &self.cursor
    }

    /// pointer behavior for explicit compositor focus actions
    pub fn pointer(&self) -> PointerConfig {
        self.pointer
    }

    /// keyboard map and repeat settings used when creating the seat
    pub fn keyboard(&self) -> &KeyboardConfig {
        &self.keyboard
    }

    /// ordered physical input-device settings
    pub fn input(&self) -> &InputConfig {
        &self.input
    }

    /// touchpad swipe declarations and shared recognition policy
    pub fn gestures(&self) -> &GestureConfig {
        &self.gestures
    }

    /// pointer-entry actions for configured output corners
    pub fn hot_corners(&self) -> &HotCornerConfig {
        &self.hot_corners
    }

    /// canonical key bindings and fully typed actions
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// named binding sets, each replacing [`Self::bindings`] while it is active
    pub fn binding_modes(&self) -> &[BindingModeSet] {
        &self.binding_modes
    }

    /// whether the power key is bound anywhere, in the default set or in a
    /// mode. general.power_key = "compositor" is inert without one
    pub fn binds_power_key(&self) -> bool {
        crate::binding::binds_power_key(&self.bindings)
            || self
                .binding_modes
                .iter()
                .any(|mode| crate::binding::binds_power_key(mode.bindings()))
    }

    /// the set one mode index selects, the default set for any index no
    /// declared mode answers to
    pub fn binding_set(&self, index: BindingModeIndex) -> &[Binding] {
        index
            .named_position()
            .and_then(|position| self.binding_modes.get(position))
            .map_or(&self.bindings, BindingModeSet::bindings)
    }

    /// the index a mode name selects, default naming the default set. Names
    /// compare exactly, the way the mode indicator displays them
    pub fn binding_mode_index(&self, name: &str) -> Option<BindingModeIndex> {
        if name == crate::DEFAULT_BINDING_MODE {
            return Some(BindingModeIndex::DEFAULT);
        }
        self.binding_modes
            .iter()
            .position(|mode| mode.name().as_str() == name)
            .map(BindingModeIndex::from_position)
    }

    /// every special workspace name this configuration addresses, in first-seen
    /// order and without duplicates
    pub fn special_names(&self) -> Vec<SpecialName> {
        let mut names: Vec<SpecialName> = Vec::new();
        let sets = std::iter::once(self.bindings())
            .chain(self.binding_modes().iter().map(BindingModeSet::bindings));
        let mut collect_names = |action: &BindingAction| {
            for member in action.members() {
                let name = match member {
                    BindingAction::ToggleSpecialWorkspace { name, .. }
                    | BindingAction::SelectSpecialWorkspace { name, .. }
                    | BindingAction::MoveToSpecialWorkspace(name) => name,
                    _ => continue,
                };
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        };
        for binding in sets.flatten() {
            collect_names(binding.action());
            if let Some(hold) = binding.hold() {
                collect_names(hold.action());
            }
            if let Some(release) = binding.release() {
                collect_names(release);
            }
        }
        for gesture in self.gestures.bindings() {
            if let crate::GestureAction::Discrete(action) = gesture.action() {
                collect_names(action);
            }
        }
        for corner in self.hot_corners.declarations() {
            collect_names(corner.action());
        }
        for rule in self.window_rules() {
            if let Some(name) = rule.policy().special()
                && !names.contains(name)
            {
                names.push(name.clone());
            }
        }
        names
    }

    /// ordered hardware-switch bindings evaluated for later real transitions.
    pub fn switch_bindings(&self) -> &[SwitchBinding] {
        &self.switch_bindings
    }

    /// Validated environment operations for future Sweets-launched processes.
    pub fn environment(&self) -> &[EnvironmentVariable] {
        &self.environment
    }

    /// direct commands launched once when this configuration starts Sweets
    pub fn startup_commands(&self) -> &[DirectCommand] {
        &self.startup_commands
    }

    /// configured logical positions matched by user-visible connector name
    pub fn monitor_rules(&self) -> &[MonitorRule] {
        &self.monitor_rules
    }

    /// configured monitor homes for numbered workspaces
    pub fn workspace_rules(&self) -> &[WorkspaceRule] {
        &self.workspace_rules
    }

    /// ordered rules carrying one-shot opening and live appearance properties.
    pub fn window_rules(&self) -> &[WindowRule] {
        &self.window_rules
    }

    /// ordered live appearance rules for layer-shell roots.
    pub fn layer_rules(&self) -> &[LayerRule] {
        &self.layer_rules
    }

    /// which programs may bind the privileged globals, read only at startup
    pub fn permissions(&self) -> &crate::PermissionPolicy {
        &self.permissions
    }

    /// deprecated Lua entry points encountered while constructing this config.
    pub fn window_rule_deprecation(&self) -> WindowRuleDeprecation {
        self.window_rule_deprecation
    }

    /// resolves live compositor appearance for one immutable opening identity.
    pub fn resolve_view_appearance(&self, identity: &ViewIdentity) -> ViewAppearance {
        resolve_view_appearance(self.window, &self.window_rules, identity)
    }

    /// resolves live compositor appearance for one layer-shell identity.
    pub fn resolve_layer_appearance(&self, identity: &LayerIdentity) -> LayerAppearance {
        resolve_layer_appearance(&self.layer_rules, identity)
    }

    /// resolves opening properties for one bounded identity without side effects.
    pub fn resolve_opening_policy(
        &self,
        identity: &ViewIdentity,
    ) -> Result<OpeningPolicy, RuleResolutionError> {
        resolve_opening_policy(&self.window_rules, identity)
    }

    pub(crate) fn general_mut(&mut self) -> &mut GeneralConfig {
        &mut self.general
    }

    pub(crate) fn set_xwayland(&mut self, xwayland: XWaylandConfig) {
        self.xwayland = xwayland;
    }

    pub(crate) fn layout_mut(&mut self) -> &mut LayoutConfig {
        &mut self.layout
    }

    pub(crate) fn layout_styles_mut(&mut self) -> &mut LayoutStylesConfig {
        &mut self.layout_styles
    }

    pub(crate) fn gaps_mut(&mut self) -> &mut GapsConfig {
        &mut self.gaps
    }

    pub(crate) fn border_mut(&mut self) -> &mut BorderConfig {
        &mut self.border
    }

    pub(crate) fn blur_mut(&mut self) -> &mut BlurConfig {
        &mut self.blur
    }

    pub(crate) fn shadow_mut(&mut self) -> &mut ShadowConfig {
        &mut self.shadow
    }

    pub(crate) fn animations_mut(&mut self) -> &mut AnimationsConfig {
        &mut self.animations
    }

    pub(crate) fn animation_shaders_mut(&mut self) -> &mut crate::AnimationShaders {
        &mut self.animation_shaders
    }

    pub(crate) fn window_mut(&mut self) -> &mut WindowConfig {
        &mut self.window
    }

    pub(crate) fn notify_mut(&mut self) -> &mut NotifyConfig {
        &mut self.notify
    }

    pub(crate) fn mode_indicator_mut(&mut self) -> &mut ModeIndicatorConfig {
        &mut self.mode_indicator
    }

    pub(crate) fn bindings_overlay_mut(&mut self) -> &mut BindingsOverlayConfig {
        &mut self.bindings_overlay
    }

    pub(crate) fn recent_windows_mut(&mut self) -> &mut RecentWindowsConfig {
        &mut self.recent_windows
    }

    pub(crate) fn scratchpads_mut(&mut self) -> &mut Vec<crate::ScratchpadConfig> {
        &mut self.scratchpads
    }

    pub(crate) fn special_mut(&mut self) -> &mut SpecialConfig {
        &mut self.special
    }

    pub(crate) fn tabs_mut(&mut self) -> &mut crate::TabsConfig {
        &mut self.tabs
    }

    pub(crate) fn scrolling_mut(&mut self) -> &mut ScrollingConfig {
        &mut self.scrolling
    }

    pub(crate) fn cursor_mut(&mut self) -> &mut CursorConfig {
        &mut self.cursor
    }

    pub(crate) fn native_mut(&mut self) -> &mut NativeRenderConfig {
        &mut self.native
    }

    pub(crate) fn pointer_mut(&mut self) -> &mut PointerConfig {
        &mut self.pointer
    }

    pub(crate) fn keyboard_mut(&mut self) -> &mut KeyboardConfig {
        &mut self.keyboard
    }

    pub(crate) fn set_bindings(&mut self, bindings: Vec<Binding>) {
        self.bindings = bindings;
    }

    pub(crate) fn set_binding_modes(&mut self, modes: Vec<BindingModeSet>) {
        self.binding_modes = modes.into();
    }

    pub(crate) fn set_switch_bindings(&mut self, bindings: Arc<[SwitchBinding]>) {
        self.switch_bindings = bindings;
    }

    pub(crate) fn set_input(&mut self, input: InputConfig) {
        self.input = input;
    }

    pub(crate) fn set_gestures(&mut self, gestures: GestureConfig) {
        self.gestures = gestures;
    }

    pub(crate) fn set_hot_corners(&mut self, corners: HotCornerConfig) {
        self.hot_corners = corners;
    }

    pub(crate) fn set_session(
        &mut self,
        environment: Arc<[EnvironmentVariable]>,
        startup_commands: Arc<[DirectCommand]>,
    ) {
        self.environment = environment;
        self.startup_commands = startup_commands;
    }

    pub(crate) fn set_output_rules(
        &mut self,
        monitor_rules: Arc<[MonitorRule]>,
        workspace_rules: Arc<[WorkspaceRule]>,
    ) {
        self.monitor_rules = monitor_rules;
        self.workspace_rules = workspace_rules;
    }

    pub(crate) fn set_window_rules(&mut self, window_rules: Arc<[WindowRule]>) {
        self.window_rules = window_rules;
    }

    pub(crate) fn set_layer_rules(&mut self, layer_rules: Arc<[LayerRule]>) {
        self.layer_rules = layer_rules;
    }

    pub(crate) fn permissions_mut(&mut self) -> &mut crate::PermissionPolicy {
        &mut self.permissions
    }

    pub(crate) fn mark_deprecated_rule_api(&mut self) {
        self.window_rule_deprecation.rule = true;
    }

    pub(crate) fn mark_deprecated_appearance_rule_api(&mut self) {
        self.window_rule_deprecation.appearance_rule = true;
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::default_for(crate::ConfigBackend::Native)
    }
}

impl Config {
    /// authoritative defaults resolved for one backend
    pub fn default_for(backend: crate::ConfigBackend) -> Self {
        let general = GeneralConfig::default();
        let bindings = emergency_bindings(general.effective_mod_key(backend));
        Self {
            general,
            native: NativeRenderConfig::default(),
            xwayland: XWaylandConfig::default(),
            layout: LayoutConfig::default(),
            layout_styles: LayoutStylesConfig::default(),
            gaps: GapsConfig::default(),
            border: BorderConfig::default(),
            blur: BlurConfig::default(),
            shadow: ShadowConfig::default(),
            animations: AnimationsConfig::default(),
            animation_shaders: crate::AnimationShaders::default(),
            window: WindowConfig::default(),
            notify: NotifyConfig::default(),
            mode_indicator: ModeIndicatorConfig::default(),
            bindings_overlay: BindingsOverlayConfig::default(),
            recent_windows: RecentWindowsConfig::default(),
            overview: crate::OverviewConfig::default(),
            special: SpecialConfig::default(),
            scratchpads: Vec::new(),
            scrolling: ScrollingConfig::default(),
            tabs: crate::TabsConfig::default(),
            cursor: CursorConfig::default(),
            pointer: PointerConfig::default(),
            keyboard: KeyboardConfig::default(),
            input: InputConfig::default(),
            gestures: GestureConfig::default(),
            hot_corners: HotCornerConfig::default(),
            bindings,
            binding_modes: Arc::from([]),
            switch_bindings: Arc::from([]),
            environment: Arc::from([]),
            startup_commands: Arc::from([]),
            monitor_rules: Arc::from([]),
            workspace_rules: Arc::from([]),
            window_rules: Arc::from([]),
            layer_rules: Arc::from([]),
            permissions: crate::PermissionPolicy::default(),
            window_rule_deprecation: WindowRuleDeprecation::default(),
        }
    }
}

/// Native DRM rendering preferences. Each field can only veto a plane.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeRenderConfig {
    disable_cursor_plane: bool,
    disable_direct_scanout: bool,
}

impl NativeRenderConfig {
    pub fn disable_cursor_plane(self) -> bool {
        self.disable_cursor_plane
    }

    pub(crate) fn set_disable_cursor_plane(&mut self, disabled: bool) {
        self.disable_cursor_plane = disabled;
    }

    pub fn disable_direct_scanout(self) -> bool {
        self.disable_direct_scanout
    }

    pub(crate) fn set_disable_direct_scanout(&mut self, disabled: bool) {
        self.disable_direct_scanout = disabled;
    }
}

/// rootless XWayland startup and output policy
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct XWaylandConfig {
    enabled: bool,
    primary_output: Option<crate::MonitorSelector>,
}

impl XWaylandConfig {
    /// whether Sweets should start its private rootless XWayland server
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Preferred RandR primary output, resolved against enabled monitors.
    pub fn primary_output(&self) -> Option<&crate::MonitorSelector> {
        self.primary_output.as_ref()
    }

    pub(crate) fn new(enabled: bool, primary_output: Option<crate::MonitorSelector>) -> Self {
        Self {
            enabled,
            primary_output,
        }
    }
}

/// which workspace covers a foreground window opening may release
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExitCoverOnOpen {
    pub maximized: bool,
    pub fullscreen: bool,
}

/// general compositor settings
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GeneralConfig {
    icon_theme: Option<String>,
    background: crate::Background,
    background_artwork: Option<crate::BackgroundArtwork>,
    mod_key: ModKey,
    mod_key_nested: Option<ModKey>,
    workspace_mode: WorkspaceMode,
    workspace_shown_elsewhere: WorkspaceShownElsewhere,
    workspace_count: u8,
    workspace_move_follow: bool,
    workspace_back_and_forth: bool,
    workspace_wrap: bool,
    workspace_skip_empty: bool,
    primary_selection: bool,
    focus_cross_monitor: bool,
    focus_direction_only_overlap: bool,
    exit_cover_on_open: ExitCoverOnOpen,
    move_cross_monitor: bool,
    drag_center_cursor: bool,
    drag_toggle_floating: bool,
    snap: SnapConfig,
    border_resize: crate::BorderResize,
    render_unfocused_fps: RenderUnfocusedFps,
    insert_hint: Option<crate::BorderPaint>,
    spawn_origin: SpawnOrigin,
    lid_switch: LidSwitch,
    power_key: PowerKey,
    lock_restart: Option<crate::DirectCommand>,
    quit_timeout: u16,
}

/// Upper bound on the polite quit wait, in seconds.
pub const QUIT_TIMEOUT_MAX_SECS: u16 = 120;

impl GeneralConfig {
    /// Time to wait for windows to close before returning to the session.
    pub fn quit_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.quit_timeout))
    }

    pub(crate) fn set_quit_timeout(&mut self, seconds: u16) {
        self.quit_timeout = seconds;
    }

    /// which cover kinds yield to an ordinary new window
    pub fn exit_cover_on_open(&self) -> ExitCoverOnOpen {
        self.exit_cover_on_open
    }

    pub(crate) fn exit_cover_on_open_mut(&mut self) -> &mut ExitCoverOnOpen {
        &mut self.exit_cover_on_open
    }

    /// Icon theme for application fallback, or none when fallback is disabled.
    pub fn icon_theme(&self) -> Option<&str> {
        self.icon_theme.as_deref()
    }

    pub(crate) fn set_icon_theme(&mut self, theme: Option<String>) {
        self.icon_theme = theme;
    }

    /// the desktop paint inherited by outputs without an override
    pub fn background(&self) -> &crate::Background {
        &self.background
    }

    /// static SVG artwork over the background, or none when disabled
    pub fn background_artwork(&self) -> Option<&crate::BackgroundArtwork> {
        self.background_artwork.as_ref()
    }

    pub(crate) fn set_background_artwork(&mut self, artwork: Option<crate::BackgroundArtwork>) {
        self.background_artwork = artwork;
    }

    /// base modifier for MOD, before the optional nested override
    pub fn mod_key(&self) -> ModKey {
        self.mod_key
    }

    /// optional MOD override for the nested backend
    pub fn mod_key_nested(&self) -> Option<ModKey> {
        self.mod_key_nested
    }

    pub(crate) fn effective_mod_key(&self, backend: crate::ConfigBackend) -> ModKey {
        if backend == crate::ConfigBackend::Nested {
            self.mod_key_nested.unwrap_or(self.mod_key)
        } else {
            self.mod_key
        }
    }

    /// how numbered workspaces are shared between monitors
    pub fn workspace_mode(&self) -> WorkspaceMode {
        self.workspace_mode
    }

    /// what a numbered workspace action does when another output shows it
    pub fn workspace_shown_elsewhere(&self) -> WorkspaceShownElsewhere {
        self.workspace_shown_elsewhere
    }

    /// number of usable numbered workspaces
    pub fn workspace_count(&self) -> u8 {
        self.workspace_count
    }

    /// whether moving a window to a workspace also selects that workspace
    pub fn workspace_move_follow(&self) -> bool {
        self.workspace_move_follow
    }

    /// whether re-selecting the workspace an output already shows returns to its previous one
    pub fn workspace_back_and_forth(&self) -> bool {
        self.workspace_back_and_forth
    }

    /// whether relative workspace navigation wraps at the configured bounds
    pub fn workspace_wrap(&self) -> bool {
        self.workspace_wrap
    }

    /// whether relative workspace navigation passes over empty workspaces
    pub fn workspace_skip_empty(&self) -> bool {
        self.workspace_skip_empty
    }

    /// whether new Wayland clients may bind the primary-selection global
    pub fn primary_selection(&self) -> bool {
        self.primary_selection
    }

    /// whether directional focus may continue onto an adjacent monitor
    pub fn focus_cross_monitor(&self) -> bool {
        self.focus_cross_monitor
    }

    /// whether ordinary directional focus refuses local off-axis fallback
    pub fn focus_direction_only_overlap(&self) -> bool {
        self.focus_direction_only_overlap
    }

    /// whether directional movement may carry a window onto an adjacent monitor
    pub fn move_cross_monitor(&self) -> bool {
        self.move_cross_monitor
    }

    /// whether a compositor-initiated tiled move starts centered under the pointer
    pub fn drag_center_cursor(&self) -> bool {
        self.drag_center_cursor
    }

    /// whether right-click changes placement during a compositor move
    pub fn drag_toggle_floating(&self) -> bool {
        self.drag_toggle_floating
    }

    /// edge snapping applied to a floating window's pointer grab
    pub fn snap(&self) -> SnapConfig {
        self.snap
    }

    /// bare pointer press on a windows border resizes it, and how
    /// far outside that border the grab area reaches
    pub fn border_resize(&self) -> crate::BorderResize {
        self.border_resize
    }

    /// enforced pacing cap for windows whose `render_unfocused` rule is set
    pub fn render_unfocused_fps(&self) -> RenderUnfocusedFps {
        self.render_unfocused_fps
    }

    /// paint for where a dragged tiled window would land, None when off
    pub fn insert_hint(&self) -> Option<crate::BorderPaint> {
        self.insert_hint
    }

    /// where a launched window opens and for how long
    pub fn spawn_origin(&self) -> SpawnOrigin {
        self.spawn_origin
    }

    /// what closing the laptop lid does to the internal panel
    pub fn lid_switch(&self) -> LidSwitch {
        self.lid_switch
    }

    /// who owns the power key while Sweets is running
    pub fn power_key(&self) -> PowerKey {
        self.power_key
    }

    /// optional direct argv used to restart a crashed session locker
    pub fn lock_restart(&self) -> Option<&crate::DirectCommand> {
        self.lock_restart.as_ref()
    }

    pub(crate) fn set_background(&mut self, background: crate::Background) {
        self.background = background;
    }

    pub(crate) fn set_mod_key(&mut self, mod_key: ModKey) {
        self.mod_key = mod_key;
    }

    pub(crate) fn set_mod_key_nested(&mut self, mod_key: ModKey) {
        self.mod_key_nested = Some(mod_key);
    }

    pub(crate) fn set_workspace_mode(&mut self, workspace_mode: WorkspaceMode) {
        self.workspace_mode = workspace_mode;
    }

    pub(crate) fn set_workspace_shown_elsewhere(&mut self, policy: WorkspaceShownElsewhere) {
        self.workspace_shown_elsewhere = policy;
    }

    pub(crate) fn set_workspace_count(&mut self, workspace_count: u8) {
        self.workspace_count = workspace_count;
    }

    pub(crate) fn set_workspace_move_follow(&mut self, follow: bool) {
        self.workspace_move_follow = follow;
    }

    pub(crate) fn set_workspace_back_and_forth(&mut self, enabled: bool) {
        self.workspace_back_and_forth = enabled;
    }

    pub(crate) fn set_workspace_wrap(&mut self, enabled: bool) {
        self.workspace_wrap = enabled;
    }

    pub(crate) fn set_workspace_skip_empty(&mut self, enabled: bool) {
        self.workspace_skip_empty = enabled;
    }

    pub(crate) fn set_primary_selection(&mut self, enabled: bool) {
        self.primary_selection = enabled;
    }

    pub(crate) fn set_focus_cross_monitor(&mut self, enabled: bool) {
        self.focus_cross_monitor = enabled;
    }

    pub(crate) fn set_focus_direction_only_overlap(&mut self, enabled: bool) {
        self.focus_direction_only_overlap = enabled;
    }

    pub(crate) fn set_move_cross_monitor(&mut self, enabled: bool) {
        self.move_cross_monitor = enabled;
    }

    pub(crate) fn set_drag_toggle_floating(&mut self, enabled: bool) {
        self.drag_toggle_floating = enabled;
    }

    pub(crate) fn set_drag_center_cursor(&mut self, enabled: bool) {
        self.drag_center_cursor = enabled;
    }

    pub(crate) fn set_snap(&mut self, snap: SnapConfig) {
        self.snap = snap;
    }

    pub(crate) fn border_resize_mut(&mut self) -> &mut crate::BorderResize {
        &mut self.border_resize
    }

    pub(crate) fn set_render_unfocused_fps(&mut self, fps: RenderUnfocusedFps) {
        self.render_unfocused_fps = fps;
    }

    pub(crate) fn set_insert_hint(&mut self, paint: Option<crate::BorderPaint>) {
        self.insert_hint = paint;
    }

    pub(crate) fn spawn_origin_mut(&mut self) -> &mut SpawnOrigin {
        &mut self.spawn_origin
    }

    pub(crate) fn set_lid_switch(&mut self, lid_switch: LidSwitch) {
        self.lid_switch = lid_switch;
    }

    pub(crate) fn set_power_key(&mut self, power_key: PowerKey) {
        self.power_key = power_key;
    }

    pub(crate) fn set_lock_restart(&mut self, command: crate::DirectCommand) {
        self.lock_restart = Some(command);
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            icon_theme: Some("hicolor".to_owned()),
            background: crate::Background::default(),
            background_artwork: Some(crate::BackgroundArtwork::default()),
            mod_key: ModKey::Super,
            mod_key_nested: None,
            workspace_mode: WorkspaceMode::default(),
            workspace_shown_elsewhere: WorkspaceShownElsewhere::default(),
            workspace_count: DEFAULT_WORKSPACE_COUNT,
            workspace_move_follow: false,
            workspace_back_and_forth: false,
            workspace_wrap: false,
            workspace_skip_empty: false,
            primary_selection: true,
            focus_cross_monitor: true,
            focus_direction_only_overlap: false,
            exit_cover_on_open: ExitCoverOnOpen::default(),
            move_cross_monitor: true,
            drag_center_cursor: true,
            drag_toggle_floating: false,
            snap: SnapConfig::default(),
            border_resize: crate::BorderResize::default(),
            render_unfocused_fps: RenderUnfocusedFps::default(),
            insert_hint: Some(crate::BorderPaint::solid(Rgba::new(0xc2, 0x7a, 0xff, 0x80))),
            spawn_origin: SpawnOrigin::default(),
            lid_switch: LidSwitch::default(),
            power_key: PowerKey::default(),
            lock_restart: None,
            quit_timeout: 30,
        }
    }
}

/// relationship between numbered workspaces and monitors
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkspaceMode {
    #[default]
    Shared,
    PerMonitor,
}

/// policy for a shared workspace already visible on another output
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkspaceShownElsewhere {
    #[default]
    Select,
    Swap,
}

impl WorkspaceShownElsewhere {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("select") {
            Some(Self::Select)
        } else if name.eq_ignore_ascii_case("swap") {
            Some(Self::Swap)
        } else {
            None
        }
    }
}

impl WorkspaceMode {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("shared") {
            Some(Self::Shared)
        } else if name.eq_ignore_ascii_case("per_monitor") {
            Some(Self::PerMonitor)
        } else {
            None
        }
    }
}

/// what closing the laptop lid does to the internal panel
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LidSwitch {
    #[default]
    DisablePanel,
    None,
}

impl LidSwitch {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("disable_panel") {
            Some(Self::DisablePanel)
        } else if name.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else {
            None
        }
    }

    /// whether a shut lid should take the internal panels out of the topology
    pub fn disables_panel(self) -> bool {
        matches!(self, Self::DisablePanel)
    }
}

/// who handles the power key while Sweets is running
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PowerKey {
    /// logind keeps the key and acts on it, normally by powering off
    #[default]
    System,
    /// Sweets holds a logind inhibitor so an XF86PowerOff binding runs instead
    Compositor,
}

impl PowerKey {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("system") {
            Some(Self::System)
        } else if name.eq_ignore_ascii_case("compositor") {
            Some(Self::Compositor)
        } else {
            None
        }
    }

    /// whether Sweets should take the key away from the system
    pub fn inhibits_system(self) -> bool {
        matches!(self, Self::Compositor)
    }
}

/// how a maximized window fills its workspace
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MaximizeMode {
    /// keep the usual outer gaps and window decorations
    #[default]
    Gaps,
    /// fill the work area with square, undecorated edges
    Edges,
}

/// initial layout policy
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayoutConfig {
    default: LayoutKind,
    maximize: MaximizeMode,
    master_percent: u8,
    master_count: MasterCount,
    center_when_single_stack: bool,
    master_position: MasterPosition,
    new_window: NewWindowPlacement,
    reorder_ratio: ReorderRatio,
    floating_placement: crate::FloatingPlacement,
    floating_step: u16,
    gaps_step: u16,
    cycle: Vec<LayoutKind>,
    struts: crate::Edges,
}

/// smallest accepted keyboard floating move and resize step, in logical pixels
pub const FLOATING_STEP_MIN: i32 = 1;
/// largest accepted keyboard floating move and resize step, in logical pixels
pub const FLOATING_STEP_MAX: i32 = 1024;

/// keyboard floating step used when the configuration names none
const DEFAULT_FLOATING_STEP: u16 = 50;
/// smallest accepted runtime gaps step, in logical pixels
pub const GAPS_STEP_MIN: i32 = 1;
/// largest accepted runtime gaps step, in logical pixels
pub const GAPS_STEP_MAX: i32 = GapsConfig::MAX as i32;
/// runtime gaps step used when the configuration names none
const DEFAULT_GAPS_STEP: u16 = 5;

impl LayoutConfig {
    /// layout new workspaces start in
    pub fn default_layout(&self) -> LayoutKind {
        self.default
    }

    /// how a maximized window fills its workspace
    pub fn maximize(&self) -> MaximizeMode {
        self.maximize
    }

    /// initial split-axis percentage of the master tile on every workspace
    pub fn master_percent(&self) -> u8 {
        self.master_percent
    }

    /// initial number of windows in the master area on every workspace
    pub fn master_count(&self) -> MasterCount {
        self.master_count
    }

    /// keep the centered master in place when exactly one stack window remains
    pub fn center_when_single_stack(&self) -> bool {
        self.center_when_single_stack
    }

    /// initial side or axis of the master area on every workspace
    pub fn master_position(&self) -> MasterPosition {
        self.master_position
    }

    /// where a newly mapped tiled window joins its workspace
    pub fn new_window(&self) -> NewWindowPlacement {
        self.new_window
    }

    /// fraction of a neighboring tile crossed before a drag reorders past it
    pub fn reorder_ratio(&self) -> ReorderRatio {
        self.reorder_ratio
    }

    /// Automatic placement for newly opened ordinary floating windows.
    pub fn floating_placement(&self) -> crate::FloatingPlacement {
        self.floating_placement
    }

    /// logical pixels one keyboard floating move or resize action travels
    pub fn floating_step(&self) -> u16 {
        self.floating_step
    }

    /// logical pixels one runtime gap adjustment travels
    pub fn gaps_step(&self) -> u16 {
        self.gaps_step
    }

    /// ordered layouts visited by the layout-cycle actions
    pub fn cycle(&self) -> &[LayoutKind] {
        &self.cycle
    }

    /// per-edge margin no window or layer surface may claim
    pub fn struts(&self) -> crate::Edges {
        self.struts
    }

    pub(crate) fn set_default(&mut self, default: LayoutKind) {
        self.default = default;
    }

    pub(crate) fn set_maximize(&mut self, mode: MaximizeMode) {
        self.maximize = mode;
    }

    pub(crate) fn set_master_percent(&mut self, master_percent: u8) {
        self.master_percent = master_percent;
    }

    pub(crate) fn set_master_count(&mut self, master_count: MasterCount) {
        self.master_count = master_count;
    }

    pub(crate) fn set_center_when_single_stack(&mut self, enabled: bool) {
        self.center_when_single_stack = enabled;
    }

    pub(crate) fn set_master_position(&mut self, master_position: MasterPosition) {
        self.master_position = master_position;
    }

    pub(crate) fn set_new_window(&mut self, placement: NewWindowPlacement) {
        self.new_window = placement;
    }

    pub(crate) fn set_reorder_ratio(&mut self, ratio: ReorderRatio) {
        self.reorder_ratio = ratio;
    }

    pub(crate) fn set_floating_placement(&mut self, placement: crate::FloatingPlacement) {
        self.floating_placement = placement;
    }

    pub(crate) fn set_floating_step(&mut self, step: u16) {
        self.floating_step = step;
    }

    pub(crate) fn set_gaps_step(&mut self, step: u16) {
        self.gaps_step = step;
    }

    pub(crate) fn set_cycle(&mut self, cycle: Vec<LayoutKind>) {
        self.cycle = cycle;
    }

    pub(crate) fn set_struts(&mut self, struts: crate::Edges) {
        self.struts = struts;
    }
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            default: LayoutKind::Tile,
            maximize: MaximizeMode::default(),
            master_percent: 50,
            master_count: MasterCount::default(),
            center_when_single_stack: false,
            master_position: MasterPosition::default(),
            new_window: NewWindowPlacement::default(),
            reorder_ratio: ReorderRatio::default(),
            floating_placement: crate::FloatingPlacement::default(),
            floating_step: DEFAULT_FLOATING_STEP,
            gaps_step: DEFAULT_GAPS_STEP,
            cycle: LayoutKind::ALL.to_vec(),
            struts: crate::Edges::default(),
        }
    }
}

/// validated number of windows a master/stack layout puts in its master area
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub struct MasterCount(u8);

impl MasterCount {
    /// one master, which is every layout's behavior without the setting
    pub const MIN: u8 = 1;
    /// largest accepted master count
    pub const MAX: u8 = 16;

    /// validates a master count
    pub fn new(value: u8) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&value)
            .then_some(Self(value))
    }

    /// returns the validated count
    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for MasterCount {
    fn default() -> Self {
        Self(Self::MIN)
    }
}

/// validated fraction of a neighboring tile required for drag reordering
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReorderRatio(f64);

impl ReorderRatio {
    /// smallest accepted drag-reorder threshold
    pub const MIN: f64 = 0.1;
    /// largest accepted drag-reorder threshold
    pub const MAX: f64 = 0.9;

    /// validates a finite drag-reorder threshold
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (Self::MIN..=Self::MAX).contains(&value)).then_some(Self(value))
    }

    /// returns the validated fraction
    pub fn value(self) -> f64 {
        self.0
    }
}

// reorderRatio can contain only finite values, so its equality is reflexive.
impl Eq for ReorderRatio {}

impl Default for ReorderRatio {
    fn default() -> Self {
        Self(0.3)
    }
}

/// enforced cap on how often a `render_unfocused` window that is drawn nowhere
/// is given a frame callback
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderUnfocusedFps(u8);

impl RenderUnfocusedFps {
    /// slowest accepted pacing rate
    pub const MIN: u8 = 1;
    /// fastest accepted pacing rate
    pub const MAX: u8 = 60;

    /// validates a configured rate in frames per second
    pub fn new(value: u8) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&value)
            .then_some(Self(value))
    }

    /// returns the validated rate in frames per second
    pub fn value(self) -> u8 {
        self.0
    }

    /// the interval one paced surface waits between frame callbacks
    pub fn interval(self) -> std::time::Duration {
        std::time::Duration::from_nanos(1_000_000_000 / u64::from(self.0.max(Self::MIN)))
    }
}

impl Default for RenderUnfocusedFps {
    fn default() -> Self {
        Self(15)
    }
}

/// places a window launched by a `spawn` binding on the workspace the binding
/// ran on, for as long as its activation token lives
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpawnOrigin {
    enabled: bool,
    timeout_seconds: u16,
}

impl SpawnOrigin {
    /// shortest accepted token lifetime, in seconds
    pub const TIMEOUT_MIN: u16 = 1;
    /// longest accepted token lifetime, in seconds
    pub const TIMEOUT_MAX: u16 = 600;

    /// how long a launched window may take to claim its origin, None when off
    pub fn timeout(self) -> Option<std::time::Duration> {
        self.enabled
            .then(|| std::time::Duration::from_secs(u64::from(self.timeout_seconds)))
    }

    /// token lifetime, including when implicit origin placement is disabled
    pub fn token_lifetime(self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.timeout_seconds))
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// the caller has already bounded the value to the accepted range
    pub(crate) fn set_timeout_seconds(&mut self, seconds: u16) {
        self.timeout_seconds = seconds;
    }
}

impl Default for SpawnOrigin {
    fn default() -> Self {
        Self {
            enabled: true,
            timeout_seconds: 30,
        }
    }
}

/// initial side or axis occupied by a workspace's master area
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MasterPosition {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
    Auto,
}

impl MasterPosition {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("left") {
            Some(Self::Left)
        } else if name.eq_ignore_ascii_case("right") {
            Some(Self::Right)
        } else if name.eq_ignore_ascii_case("top") {
            Some(Self::Top)
        } else if name.eq_ignore_ascii_case("bottom") {
            Some(Self::Bottom)
        } else if name.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else {
            None
        }
    }
}

/// placement of newly mapped tiled windows in workspace order
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NewWindowPlacement {
    /// insert at the front so the new window becomes master
    #[default]
    Master,
    /// append after existing tiled windows so the master remains unchanged
    Stack,
    /// insert at the first stack slot after the master area
    StackTop,
    /// insert immediately after the focused tiled window, or append
    AfterFocused,
}

impl NewWindowPlacement {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("master") {
            Some(Self::Master)
        } else if name.eq_ignore_ascii_case("stack") {
            Some(Self::Stack)
        } else if name.eq_ignore_ascii_case("stack_top") {
            Some(Self::StackTop)
        } else if name.eq_ignore_ascii_case("after_focused") {
            Some(Self::AfterFocused)
        } else {
            None
        }
    }
}

/// tiling algorithm selected for a workspace
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayoutKind {
    #[default]
    Tile,
    Monocle,
    Centered,
    Grid,
    Columns,
    Deck,
    Dwindle,
    Scrolling,
}

impl LayoutKind {
    /// every layout in Sweets' canonical registry order
    pub const ALL: [Self; 8] = [
        Self::Tile,
        Self::Monocle,
        Self::Centered,
        Self::Grid,
        Self::Columns,
        Self::Deck,
        Self::Dwindle,
        Self::Scrolling,
    ];

    /// Slot in per-layout style storage.
    pub const fn style_index(self) -> usize {
        match self {
            Self::Tile => 0,
            Self::Monocle => 1,
            Self::Centered => 2,
            Self::Grid => 3,
            Self::Columns => 4,
            Self::Deck => 5,
            Self::Dwindle => 6,
            Self::Scrolling => 7,
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("tile") {
            Some(Self::Tile)
        } else if name.eq_ignore_ascii_case("monocle") {
            Some(Self::Monocle)
        } else if name.eq_ignore_ascii_case("centered") {
            Some(Self::Centered)
        } else if name.eq_ignore_ascii_case("grid") {
            Some(Self::Grid)
        } else if name.eq_ignore_ascii_case("columns") {
            Some(Self::Columns)
        } else if name.eq_ignore_ascii_case("deck") {
            Some(Self::Deck)
        } else if name.eq_ignore_ascii_case("dwindle") {
            Some(Self::Dwindle)
        } else if name.eq_ignore_ascii_case("scrolling") {
            Some(Self::Scrolling)
        } else {
            None
        }
    }

    /// stable Lua name for this layout.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tile => "tile",
            Self::Monocle => "monocle",
            Self::Centered => "centered",
            Self::Grid => "grid",
            Self::Columns => "columns",
            Self::Deck => "deck",
            Self::Dwindle => "dwindle",
            Self::Scrolling => "scrolling",
        }
    }

    /// next layout in Sweets' canonical cycle order.
    pub fn next(self) -> Self {
        Self::ALL
            .iter()
            .position(|layout| *layout == self)
            .and_then(|index| Self::ALL.get((index + 1) % Self::ALL.len()))
            .copied()
            .unwrap_or(Self::Tile)
    }
}

/// active XKB group belongs to the whole seat or each window
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KeyboardTrackLayout {
    #[default]
    Global,
    Window,
}

/// keyboard keymap, repeat, and layout tracking settings
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyboardConfig {
    rules: String,
    model: String,
    layout: String,
    variant: String,
    options: String,
    track_layout: KeyboardTrackLayout,
    repeat_delay: i32,
    repeat_rate: i32,
    numlock: bool,
}

impl KeyboardConfig {
    /// xKB rules name, or an empty string for the XKB/environment default
    pub fn rules(&self) -> &str {
        &self.rules
    }

    /// xKB keyboard model, or an empty string for the XKB/environment default
    pub fn model(&self) -> &str {
        &self.model
    }

    /// comma-separated XKB layouts, or an empty string for the default
    pub fn layout(&self) -> &str {
        &self.layout
    }

    /// comma-separated XKB variants, or an empty string for the default
    pub fn variant(&self) -> &str {
        &self.variant
    }

    /// comma-separated XKB options, or an empty string for the default
    pub fn options(&self) -> &str {
        &self.options
    }

    /// whether the active XKB group follows each managed window
    pub fn track_layout(&self) -> KeyboardTrackLayout {
        self.track_layout
    }

    /// delay in milliseconds before key repeat begins
    pub fn repeat_delay(&self) -> i32 {
        self.repeat_delay
    }

    /// repeated key events per second; zero disables repeat
    pub fn repeat_rate(&self) -> i32 {
        self.repeat_rate
    }

    /// whether Num Lock is held as a configured locked modifier
    pub fn numlock(&self) -> bool {
        self.numlock
    }

    pub(crate) fn set_rules(&mut self, value: String) {
        self.rules = value;
    }

    pub(crate) fn set_model(&mut self, value: String) {
        self.model = value;
    }

    pub(crate) fn set_layout(&mut self, value: String) {
        self.layout = value;
    }

    pub(crate) fn set_variant(&mut self, value: String) {
        self.variant = value;
    }

    pub(crate) fn set_options(&mut self, value: String) {
        self.options = value;
    }

    pub(crate) fn set_track_layout(&mut self, value: KeyboardTrackLayout) {
        self.track_layout = value;
    }

    pub(crate) fn set_repeat_delay(&mut self, value: i32) {
        self.repeat_delay = value;
    }

    pub(crate) fn set_repeat_rate(&mut self, value: i32) {
        self.repeat_rate = value;
    }

    pub(crate) fn set_numlock(&mut self, value: bool) {
        self.numlock = value;
    }
}

impl Default for KeyboardConfig {
    fn default() -> Self {
        Self {
            rules: String::new(),
            model: String::new(),
            layout: String::new(),
            variant: String::new(),
            options: String::new(),
            track_layout: KeyboardTrackLayout::Global,
            repeat_delay: 200,
            repeat_rate: 25,
            numlock: true,
        }
    }
}

/// an 8-bit red, green, blue, and alpha color
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgba {
    channels: [u8; 4],
}

impl Rgba {
    pub(crate) const fn new(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            channels: [red, green, blue, alpha],
        }
    }

    /// returns the color as normalized renderer channels
    pub fn as_f32(self) -> [f32; 4] {
        self.channels.map(|channel| f32::from(channel) / 255.0)
    }

    /// returns the raw 8-bit RGBA channels
    pub const fn channels(self) -> [u8; 4] {
        self.channels
    }

    /// formats the color as lowercase `#rrggbbaa`
    pub fn to_hex(self) -> String {
        let [red, green, blue, alpha] = self.channels;
        format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
    }
}

#[cfg(test)]
mod lock_restart_tests {
    use std::path::Path;

    use super::WorkspaceShownElsewhere;

    #[test]
    fn workspace_shown_elsewhere_is_typed_and_defaults_to_select() {
        let source = Path::new("/test/sweets.lua");
        let default = crate::load_source(source, b"").expect("defaults");
        assert_eq!(
            default.general().workspace_shown_elsewhere(),
            WorkspaceShownElsewhere::Select
        );
        let swap = crate::load_source(
            source,
            br#"sweets.general({ workspace_shown_elsewhere = "swap" })"#,
        )
        .expect("swap policy");
        assert_eq!(
            swap.general().workspace_shown_elsewhere(),
            WorkspaceShownElsewhere::Swap
        );
        assert!(
            crate::load_source(
                source,
                br#"sweets.general({ workspace_shown_elsewhere = "move" })"#,
            )
            .is_err()
        );
    }

    #[test]
    fn lock_restart_accepts_only_bounded_direct_argv() {
        let config = crate::load_source(
            Path::new("/test/sweets.lua"),
            br#"sweets.general({ lock_restart = { "swaylock", "--daemonize" } })"#,
        )
        .expect("direct argv should load");
        let command = config.general().lock_restart().expect("restart command");
        assert_eq!(command.program(), "swaylock");
        assert_eq!(command.arguments(), &["--daemonize"]);

        let error = crate::load_source(
            Path::new("/test/sweets.lua"),
            br#"sweets.general({ lock_restart = "swaylock" })"#,
        )
        .expect_err("shell strings must be rejected");
        assert!(error.to_string().contains("direct argv table"));
    }
}
