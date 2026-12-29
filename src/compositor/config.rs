use std::{error::Error, fmt};

use tracing::{debug, info, warn};

use crate::{
    backend::BackendOutputConfigError,
    config::{ConfigWatchEvent, ReloadDecision, ReloadResult},
    notify::ConfigErrorBarContent,
    protocol::binding_mode::BindingModeReset,
};

use super::State;

impl State {
    pub(super) fn request_config_reload(&mut self) {
        self.begin_config_reload("manual");
    }

    pub(super) fn handle_config_watch_event(&mut self, event: ConfigWatchEvent) {
        let trigger = match event {
            ConfigWatchEvent::Filesystem => "filesystem",
            ConfigWatchEvent::PollFallback => "poll-fallback",
        };
        self.begin_config_reload(trigger);
    }

    fn begin_config_reload(&mut self, trigger: &'static str) {
        let generation = self.active_config.begin_reload();
        self.config_reloader.request(generation);
        info!(generation, trigger, "requested config reload");
    }

    pub(super) fn handle_config_reload_result(&mut self, result: ReloadResult) {
        match self.active_config.consider(result) {
            ReloadDecision::Stale { generation } => {
                let latest = self.active_config.latest_requested();
                debug!(generation, latest, "discarded stale config reload result");
                self.config_reloader.request(latest);
            }
            ReloadDecision::Failed {
                generation,
                error,
                watch_paths,
                mut retry_paths,
                source_graph,
            } => {
                let notification = ConfigErrorBarContent::from_config_error(&error);
                let error_message = error.to_string();
                self.active_config.record_failure(
                    generation,
                    error_message.clone(),
                    watch_paths,
                    source_graph,
                );
                for path in self.active_config.retry_paths() {
                    if !retry_paths.contains(&path) {
                        retry_paths.push(path);
                    }
                }
                self.config_watcher.replace_paths(
                    self.active_config.watch_paths(),
                    retry_paths,
                    self.active_config.latest_source_graph(),
                );
                let notify = self.active_config.current().notify().clone();
                self.show_config_error(notification, &notify);
                warn!(
                    generation,
                    %error,
                    "config reload rejected; keeping last valid config"
                );
            }
            ReloadDecision::Candidate {
                generation,
                candidate,
            } => self.apply_reload_candidate(generation, *candidate),
        }
    }

    pub(super) fn queue_config_reload_result(&mut self, result: ReloadResult) {
        self.pending_config_result = Some(result);
    }

    pub(super) fn process_pending_config_result(&mut self) {
        if self.shutdown_requested || self.fatal_error.is_some() {
            self.pending_config_result = None;
            return;
        }
        if let Some(result) = self.pending_config_result.take() {
            self.handle_config_reload_result(result);
        }
    }

    fn apply_reload_candidate(
        &mut self,
        generation: u64,
        mut candidate: crate::config::ReloadCandidate,
    ) {
        candidate.reuse_artwork(self.active_config.artwork());
        let path = candidate.path().to_path_buf();
        let origin = candidate.origin();
        let window_rule_deprecation = candidate.config().window_rule_deprecation();
        let permissions_differ = self.permission_policy_differs(candidate.config().permissions());
        let report = match self.apply_config_candidate(
            generation,
            candidate.config(),
            candidate.artwork(),
        ) {
            Ok(report) => report,
            Err(error) => {
                let watch_paths = candidate.watch_paths().to_vec();
                let source_graph = candidate.source_graph().clone();
                let notification = ConfigErrorBarContent::apply_error(&path, &error);
                let error_message = error.to_string();
                self.active_config.record_failure(
                    generation,
                    error_message.clone(),
                    watch_paths,
                    source_graph,
                );
                self.config_watcher.replace_paths(
                    self.active_config.watch_paths(),
                    self.active_config.retry_paths(),
                    self.active_config.latest_source_graph(),
                );
                let notify = self.active_config.current().notify().clone();
                self.show_config_error(notification, &notify);
                warn!(
                    generation,
                    path = %path.display(),
                    %error,
                    "config transition rejected; keeping last valid config"
                );
                return;
            }
        };

        // candidate consideration and application are synchronous on the
        // event-loop thread, so no request can advance the generation here.
        self.active_config.commit_reload(
            generation,
            candidate,
            report.window_rules_changed,
            report.visible_desktop_changed(),
        );
        self.sync_surface_output_membership();
        self.clear_drag_scroll();
        self.clear_quit_confirmation();
        // An accepted reload re-arms only after leaving the currently occupied zone.
        self.seed_hot_corners();
        if let Some(error) = self.active_config.shader_failure() {
            let content = ConfigErrorBarContent::shader_error(error);
            let notify = self.active_config.current().notify().clone();
            self.keep_config_error(content, &notify);
        } else {
            self.clear_config_error();
        }
        if report.bindings_changed {
            // an open list reads the committed set, which is only now current
            self.refresh_bindings_overlay_content();
        }
        self.config_watcher.replace_paths(
            self.active_config.watch_paths(),
            self.active_config.retry_paths(),
            self.active_config.latest_source_graph(),
        );
        if permissions_differ {
            // a reload can come from anything that can write the config file,
            // so it must not be able to widen the policy
            warn!(
                generation,
                "permission changes need a restart; the policy read at startup stays in force"
            );
        }
        if let Some(summary) = window_rule_deprecation.summary() {
            warn!(
                generation,
                %summary,
                "configuration uses a deprecated window-rule API"
            );
        }
        info!(
            generation,
            path = %path.display(),
            ?origin,
            changed = report.changed(),
            window_rules_changed = report.window_rules_changed,
            layer_rules_changed = report.layer_rules_changed,
            appearance_effect_changed = report.appearance_effect_changed,
            layer_appearance_effect_changed = report.layer_appearance_effect_changed,
            visible_desktop_changed = report.visible_desktop_changed(),
            bindings_changed = report.bindings_changed,
            gestures_changed = report.gestures_changed,
            switch_bindings_changed = report.switch_bindings_changed,
            background_changed = report.background_changed,
            keymap_changed = report.keymap_changed,
            repeat_changed = report.repeat_changed,
            numlock_changed = report.numlock_changed,
            input_changed = report.input_changed,
            default_layout_changed = report.default_layout_changed,
            maximize_mode_changed = report.maximize_mode_changed,
            master_default_changed = report.master_default_changed,
            master_position_default_changed = report.master_position_default_changed,
            master_count_default_changed = report.master_count_default_changed,
            new_window_changed = report.new_window_changed,
            reorder_ratio_changed = report.reorder_ratio_changed,
            floating_placement_changed = report.floating_placement_changed,
            floating_step_changed = report.floating_step_changed,
            gaps_step_changed = report.gaps_step_changed,
            layout_cycle_changed = report.layout_cycle_changed,
            layout_styles_changed = report.layout_styles_changed,
            gaps_changed = report.gaps_changed,
            struts_changed = report.struts_changed,
            tabs_changed = report.tabs_changed,
            overview_changed = report.overview_changed,
            border_changed = report.border_changed,
            window_changed = report.window_changed,
            blur_changed = report.blur_changed,
            shadow_changed = report.shadow_changed,
            animations_changed = report.animations_changed,
            visible_animation_changed = report.visible_animation_changed,
            notify_changed = report.notify_changed,
            mode_indicator_changed = report.mode_indicator_changed,
            bindings_overlay_changed = report.bindings_overlay_changed,
            recent_windows_changed = report.recent_windows_changed,
            special_changed = report.special_changed,
            scratchpads_changed = report.scratchpads_changed,
            cursor_changed = report.cursor_changed,
            native_render_changed = report.native_render_changed,
            pointer_changed = report.pointer_changed,
            workspace_mode_changed = report.workspace_mode_changed,
            workspace_shown_elsewhere_changed = report.workspace_shown_elsewhere_changed,
            workspace_count_changed = report.workspace_count_changed,
            workspace_move_follow_changed = report.workspace_move_follow_changed,
            workspace_back_and_forth_changed = report.workspace_back_and_forth_changed,
            workspace_wrap_changed = report.workspace_wrap_changed,
            workspace_skip_empty_changed = report.workspace_skip_empty_changed,
            primary_selection_changed = report.primary_selection_changed,
            focus_cross_monitor_changed = report.focus_cross_monitor_changed,
            focus_direction_only_overlap_changed = report.focus_direction_only_overlap_changed,
            exit_cover_on_open_changed = report.exit_cover_on_open_changed,
            quit_timeout_changed = report.quit_timeout_changed,
            move_cross_monitor_changed = report.move_cross_monitor_changed,
            drag_center_cursor_changed = report.drag_center_cursor_changed,
            drag_toggle_floating_changed = report.drag_toggle_floating_changed,
            snap_changed = report.snap_changed,
            border_resize_changed = report.border_resize_changed,
            insert_hint_changed = report.insert_hint_changed,
            render_unfocused_fps_changed = report.render_unfocused_fps_changed,
            spawn_origin_changed = report.spawn_origin_changed,
            power_key_changed = report.power_key_changed,
            visible_layout_changed = report.visible_layout_changed,
            monitor_rules_changed = report.monitor_rules_changed,
            output_positions_changed = report.output_positions_changed,
            workspace_rules_changed = report.workspace_rules_changed,
            workspace_placement_changed = report.workspace_placement_changed,
            environment_changed = report.environment_changed,
            startup_changed = report.startup_changed,
            xwayland_restart_required = report.xwayland_restart_required,
            x11_primary_output_changed = report.x11_primary_output_changed,
            "config reload applied"
        );
    }

    fn apply_config_candidate(
        &mut self,
        generation: u64,
        candidate: &sweets_config::Config,
        artwork: &Option<crate::config::artwork::Artwork>,
    ) -> Result<ConfigApplyReport, ConfigApplyError> {
        if !self.validate_scratchpads(candidate.scratchpads()) {
            return Err(ConfigApplyError::ScratchpadCapacity);
        }
        let previous = self.active_config.current().clone();
        let runtime_output_override = self.backend.has_runtime_monitor_override();
        let artwork_changed = artwork != self.active_config.artwork();
        if candidate == &previous && !runtime_output_override && !artwork_changed {
            let appearance_update =
                self.replace_appearance_rules(generation, candidate.window_rules());
            debug_assert!(!appearance_update.effective_changed);
            self.cancel_pending_shortcut_sequence();
            self.input_state().cancel_tap_candidate();
            self.input_state().cancel_binding_hold();
            self.settle_overview_for_reload();
            self.reset_binding_mode(BindingModeReset::ConfigReload);
            self.backend.clear_input_overrides();
            return Ok(ConfigApplyReport {
                visible_override_reset: self.clear_runtime_overrides(),
                ..Default::default()
            });
        }

        // compiled before anything changes, installed only once nothing else can fail
        let shaders = (candidate.animation_shaders() != previous.animation_shaders())
            .then(|| {
                self.backend.prepare_animation_shaders(
                    candidate.animation_shaders(),
                    previous.animation_shaders(),
                )
            })
            .transpose()?;

        let bindings_changed = bindings_differ(candidate, &previous);
        let gestures_changed = candidate.gestures() != previous.gestures();
        let hot_corners_changed = candidate.hot_corners() != previous.hot_corners();
        let switch_bindings_changed = candidate.switch_bindings() != previous.switch_bindings();
        let background_changed =
            candidate.general().background() != previous.general().background() || artwork_changed;
        let keymap_changed = keyboard_keymap_changed(candidate.keyboard(), previous.keyboard());
        let repeat_changed = candidate.keyboard().repeat_delay()
            != previous.keyboard().repeat_delay()
            || candidate.keyboard().repeat_rate() != previous.keyboard().repeat_rate();
        let numlock_changed = candidate.keyboard().numlock() != previous.keyboard().numlock();
        let input_changed = candidate.input() != previous.input();
        let master_default_changed =
            candidate.layout().master_percent() != previous.layout().master_percent();
        let master_position_default_changed =
            candidate.layout().master_position() != previous.layout().master_position();
        let master_count_default_changed =
            candidate.layout().master_count() != previous.layout().master_count();
        let center_when_single_stack_changed = candidate.layout().center_when_single_stack()
            != previous.layout().center_when_single_stack();
        let default_layout_changed =
            candidate.layout().default_layout() != previous.layout().default_layout();
        let maximize_mode_changed = candidate.layout().maximize() != previous.layout().maximize();
        let new_window_changed = candidate.layout().new_window() != previous.layout().new_window();
        let reorder_ratio_changed =
            candidate.layout().reorder_ratio() != previous.layout().reorder_ratio();
        let floating_placement_changed =
            candidate.layout().floating_placement() != previous.layout().floating_placement();
        let floating_step_changed =
            candidate.layout().floating_step() != previous.layout().floating_step();
        let gaps_step_changed = candidate.layout().gaps_step() != previous.layout().gaps_step();
        let layout_cycle_changed = candidate.layout().cycle() != previous.layout().cycle();
        let layout_styles_changed = candidate.layout_styles() != previous.layout_styles();
        let gaps_changed = candidate.gaps() != previous.gaps();
        let struts_changed = candidate.layout().struts() != previous.layout().struts();
        let icon_theme_changed =
            candidate.general().icon_theme() != previous.general().icon_theme();
        let tabs = candidate.tabs();
        let previous_tabs = previous.tabs();
        let tabs_changed = tabs != previous_tabs || icon_theme_changed;
        let tabs_geometry_changed = tabs.height() != previous_tabs.height()
            || tabs.gap() != previous_tabs.gap()
            || tabs.position() != previous_tabs.position()
            || tabs.hide_when_single() != previous_tabs.hide_when_single();
        let overview_changed = candidate.overview() != previous.overview();
        let scrolling_changed = candidate.scrolling() != previous.scrolling();
        let border_changed = candidate.border() != previous.border();
        let window_changed = candidate.window() != previous.window();
        let blur_changed = candidate.blur() != previous.blur();
        let shadow_changed = candidate.shadow() != previous.shadow();
        let animations_changed = candidate.animations() != previous.animations();
        let notify_changed = candidate.notify() != previous.notify();
        let mode_indicator_changed = candidate.mode_indicator() != previous.mode_indicator();
        let bindings_overlay_changed = candidate.bindings_overlay() != previous.bindings_overlay();
        let recent_windows_changed =
            candidate.recent_windows() != previous.recent_windows() || icon_theme_changed;
        let special_changed = candidate.special() != previous.special();
        let scratchpads_changed = candidate.scratchpads() != previous.scratchpads();
        let cursor_changed = candidate.cursor() != previous.cursor();
        let native_render_changed = candidate.native() != previous.native();
        let pointer_changed = candidate.pointer() != previous.pointer();
        let workspace_count_changed =
            candidate.general().workspace_count() != previous.general().workspace_count();
        let workspace_mode_changed =
            candidate.general().workspace_mode() != previous.general().workspace_mode();
        let workspace_shown_elsewhere_changed = candidate.general().workspace_shown_elsewhere()
            != previous.general().workspace_shown_elsewhere();
        let workspace_move_follow_changed = candidate.general().workspace_move_follow()
            != previous.general().workspace_move_follow();
        let workspace_back_and_forth_changed = candidate.general().workspace_back_and_forth()
            != previous.general().workspace_back_and_forth();
        let workspace_wrap_changed =
            candidate.general().workspace_wrap() != previous.general().workspace_wrap();
        let workspace_skip_empty_changed =
            candidate.general().workspace_skip_empty() != previous.general().workspace_skip_empty();
        let primary_selection_changed =
            candidate.general().primary_selection() != previous.general().primary_selection();
        let focus_cross_monitor_changed =
            candidate.general().focus_cross_monitor() != previous.general().focus_cross_monitor();
        let focus_direction_only_overlap_changed =
            candidate.general().focus_direction_only_overlap()
                != previous.general().focus_direction_only_overlap();
        let exit_cover_on_open_changed =
            candidate.general().exit_cover_on_open() != previous.general().exit_cover_on_open();
        let quit_timeout_changed =
            candidate.general().quit_timeout() != previous.general().quit_timeout();
        let move_cross_monitor_changed =
            candidate.general().move_cross_monitor() != previous.general().move_cross_monitor();
        let drag_toggle_floating_changed =
            candidate.general().drag_toggle_floating() != previous.general().drag_toggle_floating();
        let drag_center_cursor_changed =
            candidate.general().drag_center_cursor() != previous.general().drag_center_cursor();
        let snap_changed = candidate.general().snap() != previous.general().snap();
        let border_resize_changed =
            candidate.general().border_resize() != previous.general().border_resize();
        let insert_hint_changed =
            candidate.general().insert_hint() != previous.general().insert_hint();
        let render_unfocused_fps_changed =
            candidate.general().render_unfocused_fps() != previous.general().render_unfocused_fps();
        let spawn_origin_changed =
            candidate.general().spawn_origin() != previous.general().spawn_origin();
        let power_key_changed = candidate.general().power_key() != previous.general().power_key();
        let monitor_rules_changed =
            candidate.monitor_rules() != previous.monitor_rules() || runtime_output_override;
        let workspace_rules_changed = candidate.workspace_rules() != previous.workspace_rules();
        let window_rules_changed = candidate.window_rules() != previous.window_rules();
        let layer_rules_changed = candidate.layer_rules() != previous.layer_rules();
        let environment_changed = candidate.environment() != previous.environment();
        let startup_changed = candidate.startup_commands() != previous.startup_commands();
        let xwayland_restart_required =
            candidate.xwayland().enabled() != previous.xwayland().enabled();
        let x11_primary_output_changed =
            candidate.xwayland().primary_output() != previous.xwayland().primary_output();
        if monitor_rules_changed {
            self.backend
                .validate_monitor_rules(candidate.monitor_rules())?;
        }
        let keymap = keymap_changed
            .then(|| crate::config::keymap::prepare_reload(candidate.keyboard()))
            .transpose()?;

        let output_positions_changed = if monitor_rules_changed {
            self.capture_output_presentation();
            let result = self.backend.apply_monitor_rules(candidate.monitor_rules());
            self.sync_retired_gamma_controls();
            let changed = result.inspect_err(|_| self.reconcile_runtime_outputs())?;
            // inert once a selection exists, so this only matters when a
            // reload lands before the first output is chosen
            let startup = self.backend.startup_focus_output(candidate.monitor_rules());
            self.replace_startup_focus_output(startup);
            changed
        } else {
            false
        };

        self.apply_keyboard_config(
            candidate.keyboard(),
            keymap,
            repeat_changed,
            numlock_changed,
        );
        if tabs.scroll_to_switch() != previous_tabs.scroll_to_switch() {
            self.input_state().forget_tab_scroll();
        }
        if icon_theme_changed {
            self.replace_icon_theme(candidate.general().icon_theme());
        }
        // every accepted reload drops a toggle_input override, whether or not
        // the input configuration itself changed, so this runs before the
        // replacement rather than behind its flag
        self.input_state().cancel_tap_candidate();
        self.input_state().cancel_binding_hold();
        self.backend.clear_input_overrides();
        let visible_override_reset = self.clear_runtime_overrides();
        if x11_primary_output_changed {
            self.replace_x11_primary_output(candidate.xwayland().primary_output());
        }
        if input_changed {
            self.backend.replace_input_config(candidate.input());
        }
        if keymap_changed || numlock_changed {
            let leds = self.keyboard_led_state();
            self.backend.update_keyboard_leds(leds);
        }

        self.settle_overview_for_reload();
        self.reset_binding_mode(BindingModeReset::ConfigReload);
        if bindings_changed || keymap_changed {
            self.replace_bindings(candidate);
        }
        if gestures_changed {
            self.replace_gestures(candidate.gestures());
        }
        if hot_corners_changed {
            self.replace_hot_corners(candidate.hot_corners());
        }
        if mode_indicator_changed {
            self.replace_mode_indicator_config(candidate.mode_indicator());
        }
        if bindings_overlay_changed {
            self.replace_bindings_overlay_config(candidate.bindings_overlay());
        }
        if recent_windows_changed {
            self.replace_recent_windows_config(candidate.recent_windows());
        }
        if environment_changed {
            self.processes.replace_environment(candidate.environment());
        }
        let runtime = &mut **self;
        runtime
            .session
            .replace_power_key(candidate, &mut runtime.processes);
        if cursor_changed {
            self.replace_cursor_config(candidate.cursor());
            self.processes.replace_cursor(candidate.cursor());
        }
        if environment_changed {
            let runtime = &mut **self;
            runtime
                .session
                .refresh_activation_environment(&mut runtime.processes);
        }
        let native_render_effect_changed = native_render_changed
            && self
                .backend
                .replace_native_render_config(candidate.native());
        if native_render_effect_changed {
            self.request_redraw();
        }
        if pointer_changed {
            self.replace_pointer_config(candidate.pointer());
        }
        if special_changed {
            self.replace_special_config(candidate.special());
        }
        // unconditional: the name set is derived from every binding set, so a
        // comparison term of its own would be a second thing to keep in step
        // with the accessor list. Applying it is idempotent
        self.replace_special_names(&candidate.special_names());
        if scratchpads_changed {
            self.replace_scratchpads(candidate.scratchpads());
        }
        if window_changed {
            self.replace_window_config(candidate.window());
            self.capture_engine.invalidate();
        }
        if layout_styles_changed {
            self.capture_engine.invalidate();
        }
        if background_changed {
            self.backend
                .set_background(candidate.general().background().clone());
            self.backend.set_background_artwork(artwork.clone());
            self.request_redraw();
        }
        if workspace_count_changed {
            self.replace_workspace_count(candidate.general().workspace_count());
        }
        if workspace_mode_changed {
            self.replace_workspace_mode(candidate.general().workspace_mode());
        }
        if workspace_move_follow_changed {
            self.replace_workspace_move_follow(candidate.general().workspace_move_follow());
        }
        if workspace_back_and_forth_changed {
            self.replace_workspace_back_and_forth(candidate.general().workspace_back_and_forth());
        }
        if workspace_wrap_changed {
            self.replace_workspace_wrap(candidate.general().workspace_wrap());
        }
        if workspace_skip_empty_changed {
            self.replace_workspace_skip_empty(candidate.general().workspace_skip_empty());
        }
        if primary_selection_changed {
            self.replace_primary_selection(candidate.general().primary_selection());
        }
        if focus_cross_monitor_changed {
            self.replace_focus_cross_monitor(candidate.general().focus_cross_monitor());
        }
        if focus_direction_only_overlap_changed {
            self.replace_focus_direction_only_overlap(
                candidate.general().focus_direction_only_overlap(),
            );
        }
        if exit_cover_on_open_changed {
            self.replace_exit_cover_on_open(candidate.general().exit_cover_on_open());
        }
        if move_cross_monitor_changed {
            self.replace_move_cross_monitor(candidate.general().move_cross_monitor());
        }
        if drag_toggle_floating_changed {
            self.replace_drag_toggle_floating(candidate.general().drag_toggle_floating());
        }
        if drag_center_cursor_changed {
            self.replace_drag_center_cursor(candidate.general().drag_center_cursor());
        }
        if snap_changed {
            self.replace_snap(candidate.general().snap());
        }
        if border_resize_changed {
            self.replace_border_resize(candidate.general().border_resize());
        }
        if insert_hint_changed {
            self.replace_insert_hint(candidate.general().insert_hint());
        }
        if render_unfocused_fps_changed {
            self.replace_render_unfocused_fps(candidate.general().render_unfocused_fps());
        }
        if spawn_origin_changed {
            self.replace_spawn_origin(candidate.general().spawn_origin());
        }
        if new_window_changed {
            self.replace_new_window(candidate.layout().new_window());
        }
        if reorder_ratio_changed {
            self.replace_reorder_ratio(candidate.layout().reorder_ratio());
        }
        if floating_placement_changed {
            self.replace_floating_placement(candidate.layout().floating_placement());
        }
        if floating_step_changed {
            self.replace_floating_step(candidate.layout().floating_step());
        }
        if gaps_step_changed {
            self.replace_gaps_step(candidate.layout().gaps_step());
        }
        if layout_cycle_changed {
            self.replace_layout_cycle(candidate.layout().cycle());
        }
        let layout_tabs = if tabs_geometry_changed {
            Some(tabs)
        } else {
            if tabs_changed {
                self.replace_tabs_paints(tabs, icon_theme_changed);
            }
            None
        };
        let visible_layout_changed = (default_layout_changed
            || maximize_mode_changed
            || master_default_changed
            || master_position_default_changed
            || master_count_default_changed
            || center_when_single_stack_changed
            || layout_styles_changed
            || gaps_changed
            || struts_changed
            || tabs_geometry_changed
            || scrolling_changed
            || border_changed
            || monitor_rules_changed
            || workspace_rules_changed)
            && self.update_layout_config(crate::shell::LayoutConfigUpdate {
                layout: default_layout_changed.then(|| candidate.layout().default_layout()),
                maximize_mode: maximize_mode_changed.then(|| candidate.layout().maximize()),
                master_percent: master_default_changed.then(|| candidate.layout().master_percent()),
                master_position: master_position_default_changed
                    .then(|| candidate.layout().master_position()),
                master_count: master_count_default_changed
                    .then(|| candidate.layout().master_count()),
                center_when_single_stack: center_when_single_stack_changed
                    .then(|| candidate.layout().center_when_single_stack()),
                gaps: gaps_changed.then(|| candidate.gaps()),
                struts: struts_changed.then(|| candidate.layout().struts()),
                border: border_changed.then(|| candidate.border()),
                layout_styles: layout_styles_changed.then(|| candidate.layout_styles()),
                tabs: layout_tabs,
                scrolling: scrolling_changed.then(|| candidate.scrolling()),
                output_overrides: monitor_rules_changed.then(|| {
                    crate::desktop::OutputOverrides::from_resolved_rules(
                        &self
                            .backend
                            .resolve_monitor_rules(candidate.monitor_rules()),
                    )
                }),
                workspace_overrides: workspace_rules_changed.then(|| {
                    crate::desktop::WorkspaceOverrides::from_rules(candidate.workspace_rules())
                }),
            });
        let workspace_placement_changed = if output_positions_changed {
            let display = self.display_handle.clone();
            let outputs = self.backend.outputs();
            self.set_monitor_identities(self.backend.connected_for_resolution());
            let power_states = self.backend.output_power_states();
            let dma_configs = self.backend.capture_dma_configs();
            self.sync_outputs_with_workspace_rules(&display, outputs, candidate.workspace_rules());
            self.sync_output_power_modes(&power_states);
            self.update_capture_dma_configs(dma_configs);
            self.sync_output_administration();
            self.capture_engine.invalidate();
            true
        } else if workspace_rules_changed {
            self.replace_workspace_rules(candidate.workspace_rules())
        } else {
            false
        };
        if workspace_rules_changed {
            // name-only reload changes no workspace placement.
            self.sync_workspace_protocol();
        }
        if monitor_rules_changed {
            if !output_positions_changed {
                self.sync_output_administration();
            }
            self.request_redraw();
        }
        if window_rules_changed {
            self.replace_opening_rules(generation, candidate.window_rules());
            self.request_redraw();
        }
        if workspace_rules_changed || window_rules_changed {
            self.backend.log_policy_selector_resolutions(
                candidate.workspace_rules(),
                candidate.window_rules(),
            );
        }
        let appearance_update = self.replace_appearance_rules(generation, candidate.window_rules());
        let layer_appearance_update = if layer_rules_changed {
            self.replace_layer_rules(candidate.layer_rules())
        } else {
            Default::default()
        };
        let gaming_effects = super::gaming::GamingEffects::from_config(candidate, self.gaming_mode);
        let visible_blur_changed = blur_changed && self.replace_blur_config(gaming_effects.blur);
        let visible_shadow_changed =
            shadow_changed && self.replace_shadow_config(gaming_effects.shadow);
        if appearance_update.effective_changed
            || appearance_update.capture_changed
            || layer_appearance_update.effective_changed
            || visible_blur_changed
            || visible_shadow_changed
        {
            self.capture_engine.invalidate();
        }
        if appearance_update.visible_changed
            || layer_appearance_update.visible_changed
            || visible_blur_changed
            || visible_shadow_changed
        {
            self.request_redraw();
        }
        let visible_animation_changed =
            animations_changed && self.replace_animations_config(gaming_effects.animations);
        if visible_animation_changed {
            self.request_redraw();
        }
        if overview_changed {
            self.replace_overview_config(candidate.overview());
        }
        self.replace_keyboard_track_layout(candidate.keyboard().track_layout());
        self.cancel_pending_shortcut_sequence();
        if let Some(prepared) = shaders {
            let failures = self.backend.install_animation_shaders(prepared);
            self.active_config
                .set_shader_failure(failures.into_iter().next());
        }

        Ok(ConfigApplyReport {
            bindings_changed,
            gestures_changed,
            hot_corners_changed,
            switch_bindings_changed,
            background_changed,
            keymap_changed,
            repeat_changed,
            numlock_changed,
            input_changed,
            default_layout_changed,
            maximize_mode_changed,
            master_default_changed,
            master_position_default_changed,
            master_count_default_changed,
            new_window_changed,
            reorder_ratio_changed,
            floating_placement_changed,
            floating_step_changed,
            gaps_step_changed,
            layout_cycle_changed,
            layout_styles_changed,
            gaps_changed,
            struts_changed,
            tabs_changed,
            overview_changed,
            border_changed,
            window_changed,
            blur_changed,
            shadow_changed,
            animations_changed,
            visible_animation_changed,
            notify_changed,
            mode_indicator_changed,
            bindings_overlay_changed,
            recent_windows_changed,
            special_changed,
            scratchpads_changed,
            cursor_changed,
            native_render_changed,
            native_render_effect_changed,
            pointer_changed,
            workspace_mode_changed,
            workspace_shown_elsewhere_changed,
            workspace_count_changed,
            workspace_move_follow_changed,
            workspace_back_and_forth_changed,
            workspace_wrap_changed,
            workspace_skip_empty_changed,
            primary_selection_changed,
            focus_cross_monitor_changed,
            focus_direction_only_overlap_changed,
            exit_cover_on_open_changed,
            quit_timeout_changed,
            move_cross_monitor_changed,
            drag_center_cursor_changed,
            drag_toggle_floating_changed,
            snap_changed,
            border_resize_changed,
            insert_hint_changed,
            render_unfocused_fps_changed,
            spawn_origin_changed,
            power_key_changed,
            visible_layout_changed,
            monitor_rules_changed,
            output_positions_changed,
            workspace_rules_changed,
            workspace_placement_changed,
            window_rules_changed,
            layer_rules_changed,
            appearance_effect_changed: appearance_update.effective_changed,
            visible_appearance_changed: appearance_update.visible_changed,
            layer_appearance_effect_changed: layer_appearance_update.effective_changed,
            visible_layer_appearance_changed: layer_appearance_update.visible_changed,
            visible_blur_changed,
            visible_shadow_changed,
            visible_override_reset,
            environment_changed,
            startup_changed,
            xwayland_restart_required,
            x11_primary_output_changed,
        })
    }
}

#[derive(Default)]
struct ConfigApplyReport {
    bindings_changed: bool,
    gestures_changed: bool,
    hot_corners_changed: bool,
    switch_bindings_changed: bool,
    background_changed: bool,
    keymap_changed: bool,
    repeat_changed: bool,
    numlock_changed: bool,
    input_changed: bool,
    default_layout_changed: bool,
    maximize_mode_changed: bool,
    master_default_changed: bool,
    master_position_default_changed: bool,
    master_count_default_changed: bool,
    new_window_changed: bool,
    reorder_ratio_changed: bool,
    floating_placement_changed: bool,
    floating_step_changed: bool,
    gaps_step_changed: bool,
    layout_cycle_changed: bool,
    layout_styles_changed: bool,
    gaps_changed: bool,
    struts_changed: bool,
    tabs_changed: bool,
    overview_changed: bool,
    border_changed: bool,
    window_changed: bool,
    blur_changed: bool,
    shadow_changed: bool,
    animations_changed: bool,
    visible_animation_changed: bool,
    notify_changed: bool,
    mode_indicator_changed: bool,
    bindings_overlay_changed: bool,
    recent_windows_changed: bool,
    special_changed: bool,
    scratchpads_changed: bool,
    cursor_changed: bool,
    native_render_changed: bool,
    native_render_effect_changed: bool,
    pointer_changed: bool,
    workspace_mode_changed: bool,
    workspace_shown_elsewhere_changed: bool,
    workspace_count_changed: bool,
    workspace_move_follow_changed: bool,
    workspace_back_and_forth_changed: bool,
    workspace_wrap_changed: bool,
    workspace_skip_empty_changed: bool,
    primary_selection_changed: bool,
    focus_cross_monitor_changed: bool,
    focus_direction_only_overlap_changed: bool,
    exit_cover_on_open_changed: bool,
    quit_timeout_changed: bool,
    move_cross_monitor_changed: bool,
    drag_center_cursor_changed: bool,
    drag_toggle_floating_changed: bool,
    snap_changed: bool,
    border_resize_changed: bool,
    insert_hint_changed: bool,
    render_unfocused_fps_changed: bool,
    spawn_origin_changed: bool,
    power_key_changed: bool,
    visible_layout_changed: bool,
    monitor_rules_changed: bool,
    output_positions_changed: bool,
    workspace_rules_changed: bool,
    workspace_placement_changed: bool,
    window_rules_changed: bool,
    layer_rules_changed: bool,
    appearance_effect_changed: bool,
    visible_appearance_changed: bool,
    layer_appearance_effect_changed: bool,
    visible_layer_appearance_changed: bool,
    visible_blur_changed: bool,
    visible_shadow_changed: bool,
    visible_override_reset: bool,
    environment_changed: bool,
    startup_changed: bool,
    xwayland_restart_required: bool,
    x11_primary_output_changed: bool,
}

impl ConfigApplyReport {
    fn changed(&self) -> bool {
        self.bindings_changed
            || self.gestures_changed
            || self.hot_corners_changed
            || self.switch_bindings_changed
            || self.background_changed
            || self.keymap_changed
            || self.repeat_changed
            || self.numlock_changed
            || self.input_changed
            || self.default_layout_changed
            || self.maximize_mode_changed
            || self.master_default_changed
            || self.master_position_default_changed
            || self.master_count_default_changed
            || self.new_window_changed
            || self.reorder_ratio_changed
            || self.floating_placement_changed
            || self.floating_step_changed
            || self.gaps_step_changed
            || self.layout_cycle_changed
            || self.layout_styles_changed
            || self.gaps_changed
            || self.struts_changed
            || self.tabs_changed
            || self.overview_changed
            || self.border_changed
            || self.window_changed
            || self.blur_changed
            || self.shadow_changed
            || self.animations_changed
            || self.notify_changed
            || self.mode_indicator_changed
            || self.bindings_overlay_changed
            || self.recent_windows_changed
            || self.special_changed
            || self.scratchpads_changed
            || self.cursor_changed
            || self.native_render_changed
            || self.pointer_changed
            || self.workspace_mode_changed
            || self.workspace_shown_elsewhere_changed
            || self.workspace_count_changed
            || self.workspace_move_follow_changed
            || self.workspace_back_and_forth_changed
            || self.workspace_wrap_changed
            || self.workspace_skip_empty_changed
            || self.primary_selection_changed
            || self.focus_cross_monitor_changed
            || self.focus_direction_only_overlap_changed
            || self.exit_cover_on_open_changed
            || self.quit_timeout_changed
            || self.move_cross_monitor_changed
            || self.drag_center_cursor_changed
            || self.drag_toggle_floating_changed
            || self.snap_changed
            || self.border_resize_changed
            || self.insert_hint_changed
            || self.render_unfocused_fps_changed
            || self.spawn_origin_changed
            || self.power_key_changed
            || self.monitor_rules_changed
            || self.workspace_rules_changed
            || self.window_rules_changed
            || self.layer_rules_changed
            || self.environment_changed
            || self.startup_changed
            || self.xwayland_restart_required
            || self.x11_primary_output_changed
    }

    fn visible_desktop_changed(&self) -> bool {
        self.background_changed
            || self.overview_changed
            || self.visible_layout_changed
            || self.output_positions_changed
            || self.workspace_placement_changed
            || self.workspace_mode_changed
            || self.workspace_count_changed
            || self.cursor_changed
            || self.native_render_effect_changed
            || self.window_changed
            || self.visible_appearance_changed
            || self.visible_layer_appearance_changed
            || self.visible_blur_changed
            || self.visible_shadow_changed
            || self.visible_animation_changed
            || self.visible_override_reset
    }
}

#[derive(Debug)]
enum ConfigApplyError {
    ScratchpadCapacity,
    Keyboard(smithay::input::keyboard::Error),
    OutputConfig(BackendOutputConfigError),
    AnimationShader(crate::rendering::animation_shader::AnimationShaderError),
}

impl fmt::Display for ConfigApplyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ScratchpadCapacity => formatter.write_str("scratchpad registry is full of active or retained tools; release a retired tool first"),
            Self::Keyboard(error) => write!(formatter, "keyboard configuration failed: {error}"),
            Self::OutputConfig(error) => {
                write!(formatter, "output configuration failed: {error}")
            }
            Self::AnimationShader(error) => error.fmt(formatter),
        }
    }
}

impl Error for ConfigApplyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::ScratchpadCapacity => None,
            Self::Keyboard(error) => Some(error),
            Self::OutputConfig(error) => Some(error),
            Self::AnimationShader(error) => Some(error),
        }
    }
}

impl From<smithay::input::keyboard::Error> for ConfigApplyError {
    fn from(error: smithay::input::keyboard::Error) -> Self {
        Self::Keyboard(error)
    }
}

impl From<BackendOutputConfigError> for ConfigApplyError {
    fn from(error: BackendOutputConfigError) -> Self {
        Self::OutputConfig(error)
    }
}

impl From<crate::rendering::animation_shader::AnimationShaderError> for ConfigApplyError {
    fn from(error: crate::rendering::animation_shader::AnimationShaderError) -> Self {
        Self::AnimationShader(error)
    }
}

fn keyboard_keymap_changed(
    next: &sweets_config::KeyboardConfig,
    previous: &sweets_config::KeyboardConfig,
) -> bool {
    next.rules() != previous.rules()
        || next.model() != previous.model()
        || next.layout() != previous.layout()
        || next.variant() != previous.variant()
        || next.options() != previous.options()
}

/// whether the binding configuration changed and the shortcut tries therefore
/// owe a rebuild
fn bindings_differ(candidate: &sweets_config::Config, previous: &sweets_config::Config) -> bool {
    candidate.bindings() != previous.bindings()
        || candidate.binding_modes() != previous.binding_modes()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::bindings_differ;

    fn config(source: &str) -> sweets_config::Config {
        sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("test configuration should load")
    }

    #[test]
    fn editing_only_a_mode_body_still_rebuilds_the_bindings() {
        const ENTER: &str = r#"sweets.bind("MOD+r", "mode", "resize")"#;
        let before = config(&format!(
            r#"
                {ENTER}
                sweets.mode("resize", function()
                    sweets.bind("Left", "resize_shrink")
                    sweets.bind("Escape", "mode", "default")
                end)
            "#
        ));
        let after = config(&format!(
            r#"
                {ENTER}
                sweets.mode("resize", function()
                    sweets.bind_scroll("ScrollDown", "resize_shrink")
                    sweets.bind("Escape", "mode", "default")
                end)
            "#
        ));

        assert_eq!(
            before.bindings(),
            after.bindings(),
            "the default set is identical, which is exactly what hides the edit"
        );
        assert!(
            bindings_differ(&after, &before),
            "a mode-only edit must still rebuild the tries"
        );
        assert!(!bindings_differ(&before, &before));
    }

    #[test]
    fn editing_only_allow_inhibiting_rebuilds_the_bindings() {
        let before = config(r#"sweets.bind("F2", "close")"#);
        let after = config(r#"sweets.bind("F2", "close", { allow_inhibiting = false })"#);
        assert!(bindings_differ(&after, &before));
    }

    #[test]
    fn editing_only_a_binding_option_still_rebuilds_the_bindings() {
        let plain = config(r#"sweets.bind("XF86AudioRaiseVolume", "spawn", { "up" })"#);
        let repeating = config(
            r#"sweets.bind("XF86AudioRaiseVolume", "spawn", { "up" }, { repeating = true })"#,
        );
        assert!(bindings_differ(&repeating, &plain));
    }
}
