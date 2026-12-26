use std::time::Duration;

use smithay::{
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle},
    wayland::compositor::{Barrier, BufferAssignment, SurfaceAttributes, with_states},
};
use tracing::{debug, info, trace};

use crate::{
    desktop::{OutputDescriptor, ViewId},
    layout::LayoutRect,
};

use super::{
    SceneSurface, SceneViewImage, ShellState, SurfaceDamagePolicy,
    audit::SweepKind,
    relayout::{ReadyRelayoutCandidate, ReadyRelayoutTopology, RetainedBackground},
};

mod readiness;
mod scene;
mod state;
mod strip;

use readiness::{
    ConfigureParticipant, configure_is_stale, paces_output, requires_configure_resend,
};
pub(super) use scene::{CoverKind, PresentedCover};
pub(super) use state::Presentation;
use state::{PresentedTarget, ProtocolTransition, SpecialPresentation, Transition};
pub(crate) use state::{ResizeCommitAction, ResizeTransactionTimerUpdate};

const RESIZE_TRANSACTION_TIMEOUT: Duration = Duration::from_millis(300);

/// what the coverage probe reports beside a mismatch
#[derive(Debug)]
pub(super) struct CoverageContext {
    pub(super) round: Option<u64>,
    pub(super) role: &'static str,
    pub(super) fence: Option<super::view::ConfigureFence>,
    pub(super) applied: Option<super::view::CommitEvidence>,
    pub(super) interactive_resize: bool,
}

/// what one outgoing image retains beside its pixels
#[derive(Default)]
pub(super) struct CapturedVisuals {
    pub(super) overview_tile: Option<super::overview::OverviewDeparture>,
    pub(super) effects: Vec<super::SceneBlur>,
    pub(super) shadow: Option<super::SceneBorder>,
    pub(super) dim_around: Option<super::DimAroundRequest>,
    pub(super) tabs: Vec<super::SceneElement>,
}

impl ShellState {
    pub(super) fn replace_presented_tab_paints(&mut self, config: sweets_config::TabsConfig) {
        self.presentation
            .presented
            .replace_tab_paints(config.clone());
        for view in &mut self.views {
            if let Some(super::transition::motion::GeometryMotion::Resize(resize)) =
                &mut view.motion
            {
                resize.replace_outgoing_tab_paints(&config);
            }
        }
        if let Some(active) = self
            .presentation
            .active
            .as_mut()
            .and_then(Transition::as_protocol_mut)
        {
            for (_, target) in &mut active.targets {
                if let Some(tabs) = &mut target.tabs {
                    tabs.config = config.clone();
                }
            }
        }
    }
    pub(super) fn presented_tab_bar(&self, id: ViewId) -> Option<crate::desktop::TabBar> {
        // move overlay owns its live chrome as well as its geometry
        if self.desktop.move_overlay() == Some(id) {
            return self.desktop.tab_bar(id);
        }
        self.presentation
            .presented
            .view(id)
            .map(|view| view.tabs().cloned())
            .unwrap_or_else(|| self.desktop.tab_bar(id))
            .or_else(|| {
                let super::transition::motion::GeometryMotion::Resize(resize) = self
                    .views
                    .iter()
                    .find(|view| view.id() == id)?
                    .motion
                    .as_ref()?
                else {
                    return None;
                };
                resize.outgoing_tabs().cloned()
            })
    }

    #[cfg(test)]
    pub(super) fn install_empty_held_presentation_for_test(&mut self) {
        self.presentation
            .presented
            .hold(Vec::new(), None, Vec::new(), Vec::new(), None, None);
    }

    #[cfg(test)]
    pub(super) fn has_held_presentation_for_test(&self) -> bool {
        self.presentation.presented.is_held()
    }

    pub(crate) fn presentation_transaction_is_active(&self) -> bool {
        self.presentation.is_active()
    }

    pub(crate) fn presentation_swap_is_incomplete(&self) -> bool {
        self.presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .is_some_and(ProtocolTransition::swap_is_incomplete)
    }

    pub(super) fn dropped_view_awaiting_relayout(&self) -> Option<ViewId> {
        self.pending_layout_reposition.dropped_view().or_else(|| {
            self.presentation
                .active
                .as_ref()
                .and_then(Transition::as_protocol)
                .and_then(|round| round.layout_reposition.dropped_view())
        })
    }

    /// the animating members of the transition, if it has handed off
    pub(in crate::shell) fn visual_batch(&self) -> Option<&super::relayout::RelayoutBatch> {
        self.presentation
            .active
            .as_ref()
            .and_then(Transition::as_visual)
    }

    pub(in crate::shell) fn visual_batch_mut(
        &mut self,
    ) -> Option<&mut super::relayout::RelayoutBatch> {
        self.presentation
            .active
            .as_mut()
            .and_then(Transition::as_visual_mut)
    }

    /// installs the visual phase of the transition that just handed off
    pub(in crate::shell) fn install_visual_phase(&mut self, batch: super::relayout::RelayoutBatch) {
        self.presentation.active = Some(Transition::Visual(batch));
    }

    /// retires the visual phase. A protocol round is never dropped here: the
    /// two phases share one slot precisely because they never overlap
    pub(in crate::shell) fn clear_visual_phase(&mut self) {
        if self
            .presentation
            .active
            .as_ref()
            .is_some_and(|transition| transition.as_visual().is_some())
        {
            self.presentation.active = None;
        }
    }

    pub(super) fn resize_transaction_is_queued(&self) -> bool {
        self.presentation.queued
    }

    pub(super) fn reconfigure_popups_if_transaction_idle(&mut self) -> bool {
        if self.presentation.is_active() {
            return false;
        }
        self.reconfigure_popups_for_output();
        true
    }

    #[track_caller]
    pub(super) fn capture_resize_presentation(&mut self) {
        self.settle_superseded_transitions(super::transition::ownership::CaptureSource::Topology);
        self.capture_resize_presentation_inner();
    }

    pub(super) fn retain_tiled_drop_release_presentation(
        &mut self,
        view_id: ViewId,
        outer: LayoutRect,
    ) {
        let content = outer.inset(self.desktop.border_width(view_id));
        let Some(output_name) = self
            .desktop
            .output_name_for_view(view_id)
            .map(str::to_owned)
        else {
            return;
        };
        let Some(appearance) = self.current_presented_appearance(view_id, outer) else {
            return;
        };
        let output_exclusive = self.view_presentation_is_output_confined(view_id);
        self.presentation.presented.set_view(
            view_id,
            (outer, content),
            output_name,
            output_exclusive,
            appearance,
            self.presented_tab_bar(view_id),
        );
    }

    pub(super) fn capture_workspace_switch_presentation(&mut self) {
        use super::transition::ownership::CaptureSource;

        let source = if self.desktop.special_hides_on_workspace_change()
            && self.desktop.special_workspace_visible()
        {
            CaptureSource::Workspaces
        } else {
            CaptureSource::NumberedWorkspace
        };
        self.settle_superseded_transitions(source);
        self.capture_resize_presentation_inner();
    }

    pub(super) fn capture_special_workspace_presentation(&mut self) {
        self.settle_superseded_transitions(
            super::transition::ownership::CaptureSource::SpecialWorkspace,
        );
        self.capture_resize_presentation_inner();
    }

    pub(in crate::shell) fn capture_resize_presentation_inner(&mut self) {
        if self.presentation.is_active() {
            return;
        }
        self.audit_settled_presentation(SweepKind::Capture);
        let opening_materialized = self.opening_presentations_are_materialized();
        if opening_materialized {
            self.capture_presentation_membership();
        }
        let ids = self.views.iter().map(|view| view.id()).collect::<Vec<_>>();
        let targets = ids
            .into_iter()
            .filter_map(|id| {
                let (outer, content, output_name, output_exclusive) = self
                    .resize_accepted_target(id)
                    .map(|(outer, content, output, output_exclusive)| {
                        (outer, content, output.to_owned(), output_exclusive)
                    })
                    .or_else(|| {
                        self.movement_accepted_target(id).map(
                            |(outer, content, output, output_exclusive)| {
                                (outer, content, output.to_owned(), output_exclusive)
                            },
                        )
                    })
                    .or_else(|| {
                        let (outer, content) = self.retained_background_geometry(id)?;
                        let output_name = self
                            .presentation
                            .presented
                            .view(id)
                            .map(|presented| presented.output_name().to_owned())
                            .or_else(|| self.desktop.output_name_for_view(id).map(str::to_owned))?;
                        Some((outer, content, output_name, false))
                    })
                    .or_else(|| {
                        let frame = self.window_visual_frame(id)?;
                        Some((
                            frame.geometry().outer(),
                            frame.geometry().content(),
                            frame.output_name().to_owned(),
                            self.view_presentation_is_output_confined(id),
                        ))
                    })?;
                Some((
                    id,
                    outer,
                    content,
                    output_name,
                    output_exclusive,
                    self.current_presented_appearance(id, outer)?,
                ))
            })
            .collect::<Vec<_>>();
        for (id, outer, content, output_name, output_exclusive, appearance) in targets {
            // read before the settle below retires the transition that knows it
            let drawn = self.resize_accepted_drawn(id);
            self.presentation.presented.set_view(
                id,
                (outer, content),
                output_name,
                output_exclusive,
                appearance,
                self.presented_tab_bar(id),
            );
            self.presentation.presented.set_view_drawn(id, drawn);
        }
        // keep slot geometry stable while the first opening frame establishes membership
        if opening_materialized {
            self.hold_window_movements();
            self.hold_window_resizes();
        }
    }

    /// the covering windows of `order`, which is one half of the global sample
    fn presented_covers(&self, order: &[ViewId]) -> Vec<PresentedCover> {
        order
            .iter()
            .copied()
            .filter_map(|view| {
                let kind = if self.desktop.is_fullscreen(view) {
                    CoverKind::Fullscreen
                } else if self.desktop.is_maximized(view) {
                    CoverKind::Maximized
                } else if self.desktop.is_layout_cover(view) {
                    CoverKind::Layout
                } else {
                    return None;
                };
                Some(PresentedCover { view, kind })
            })
            .collect()
    }

    /// re-anchors a held view whose output has gone
    /// carries every held rectangle along with an output that only changes its global position.
    ///
    /// the pixels stay where they are on that monitor, so the change is neither a motion to
    /// animate nor a place to draw the held image at.
    pub(super) fn shift_presentation_with_outputs(&mut self, outputs: &[OutputDescriptor]) {
        for output in outputs {
            let Some(previous) = self.desktop.output_bounds(output.name()) else {
                continue;
            };
            let next = output.bounds().location;
            let by = (
                next.0.saturating_sub(previous.location.0),
                next.1.saturating_sub(previous.location.1),
            );
            if by == (0, 0) {
                continue;
            }
            debug!(
                output = output.name(),
                ?by,
                "moved the held presentation with its output"
            );
            self.presentation.presented.shift_output(output.name(), by);
            if let Some(round) = self
                .presentation
                .active
                .as_mut()
                .and_then(Transition::as_protocol_mut)
            {
                round.shift_output(output.name(), by);
            }
        }
    }

    pub(super) fn rehome_views_from_departed_outputs(&mut self) {
        let Some(order) = self.presentation.presented.order().map(<[ViewId]>::to_vec) else {
            return;
        };
        let rehomed = order
            .into_iter()
            .filter_map(|id| {
                let held = self.presentation.presented.view(id)?;
                if self.desktop.output_bounds(held.output_name()).is_some() {
                    return None;
                }
                let held_content = held.target().1;
                let appearance = held.appearance();
                let output_name = self.desktop.output_name_for_view(id)?.to_owned();
                let target_outer = self.desktop.target(id)?;
                let target_content = self.desktop.content_target(id)?;
                // never larger than the slot it arrives in: a shrink crops the
                // old buffer safely, and overflowing would cover a neighbour
                let size = (
                    held_content.size.0.min(target_content.size.0).max(0),
                    held_content.size.1.min(target_content.size.1).max(0),
                );
                let border = self.desktop.border_width(id);
                Some((
                    id,
                    LayoutRect::new(
                        target_outer.location,
                        (
                            size.0.saturating_add(border.saturating_mul(2)),
                            size.1.saturating_add(border.saturating_mul(2)),
                        ),
                    ),
                    LayoutRect::new(target_content.location, size),
                    output_name,
                    self.desktop.presentation_is_output_confined(id),
                    appearance,
                ))
            })
            .collect::<Vec<_>>();
        for (id, outer, content, output_name, confined, appearance) in rehomed {
            debug!(
                view = ?id,
                output = %output_name,
                ?outer,
                "re-anchored a held view whose output disappeared"
            );
            self.presentation.presented.set_view(
                id,
                (outer, content),
                output_name,
                confined,
                appearance,
                self.presented_tab_bar(id),
            );
        }
    }

    fn capture_presentation_membership(&mut self) {
        let ghost = self
            .overview_drag
            .as_ref()
            .and_then(|drag| {
                self.overview_ghost_projection(drag.view)
                    .map(|projection| (drag.view, projection))
            })
            .or_else(|| self.presentation.presented.overview_ghost());
        let order = self.presentation_order().collect::<Vec<_>>();
        let covers = self.presented_covers(&order);
        let special = order
            .iter()
            .copied()
            .filter(|id| self.presented_is_special(*id))
            .collect();
        let focus = self.desktop.focused();
        let overlay = self.current_special_presentation();
        let overview = self.presented_overview();
        self.presentation
            .presented
            .hold(order, focus, covers, special, overlay, overview);
        self.presentation.presented.retain_overview_ghost(ghost);
    }

    pub(super) fn stage_resize_transaction(&mut self) {
        self.queue_overview_rebase();
        if self.interactive_resize_is_active() {
            self.presentation.interactive_resize_pending = true;
        }
        if self.presentation.is_active() {
            self.presentation.queue_latest();
            return;
        }
        if !self.resize_destination_is_materialized()
            || !self.opening_presentations_are_materialized()
        {
            self.presentation.queue_latest();
            return;
        }
        self.begin_resize_transaction();
    }

    pub(super) fn stage_minimize_transaction(&mut self, id: ViewId, restoring: bool) {
        let begin_now = !self.presentation.is_active() && self.resize_destination_is_materialized();
        let barrier = self.presentation.queue_latest_with_blocker(None);
        self.bind_minimize_transaction(id, restoring, barrier);
        if begin_now {
            self.begin_resize_transaction();
        }
    }

    pub(crate) fn resume_queued_resize_transaction(&mut self) -> bool {
        if self.presentation.is_active() || !self.presentation.queued {
            return false;
        }
        if !self.resize_destination_is_materialized()
            || !self.opening_presentations_are_materialized()
        {
            return false;
        }
        if self.visual_batch().is_some() {
            self.capture_resize_presentation_inner();
        }
        self.presentation.queued = false;
        self.begin_resize_transaction();
        true
    }

    pub(super) fn begin_vacated_slot_presentation(&mut self, view_id: ViewId) -> bool {
        if let Some(index) = self.presentation.outgoing.iter().position(|presentation| {
            presentation.kind().is_vacated_slot() && presentation.view_id() == view_id
        }) {
            let barrier = self.presentation.queue_latest_with_blocker(None);
            self.presentation.outgoing[index].rebind(Some(barrier));
            return true;
        }
        let Some((outer, content, output_name)) =
            self.presentation.presented.view(view_id).map(|presented| {
                let (outer, content) = presented.target();
                (outer, content, presented.output_name().to_owned())
            })
        else {
            return false;
        };
        let handoff = super::transition::open::OpenCloseHandoff {
            alpha: 1.0,
            visibility: 1.0,
            outer,
            content,
            anchor: outer,
            scale: 1.0,
            offset: (0, 0),
        };
        let Some(mut captured) = self.capture_closing_visuals(view_id, &output_name, &handoff)
        else {
            return false;
        };
        for effect in &mut captured.effects {
            effect.id = smithay::backend::renderer::element::Id::new();
        }
        // the window is still drawn live while its slot is covered, and that
        // run already carries its dimmer
        captured.dim_around = None;
        let special = self.presented_is_special(view_id);
        let generation = self.next_generation();
        let barrier = self.presentation.queue_latest_with_blocker(None);
        self.presentation
            .outgoing
            .push(super::OutgoingPresentation::new(
                view_id,
                output_name,
                super::OutgoingKind::VacatedSlot,
                Some(barrier),
                0,
                special,
                captured,
                super::transition::visibility::WindowVisibilityFade::new(generation, outer, None),
                self.view_block_out(view_id),
                smithay::backend::renderer::element::Id::new(),
            ));
        true
    }

    pub(crate) fn handle_close_pre_commit(
        &mut self,
        surface: &WlSurface,
        close_pointer: Option<Point<f64, Logical>>,
    ) -> ResizeCommitAction {
        let block_commit = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .is_some_and(|view| !view.is_x11());
        let barrier = self.begin_close_presentation(surface, block_commit, close_pointer);
        if block_commit {
            if let Some(id) = self
                .views
                .iter()
                .find(|view| view.root_surface() == surface)
                .map(super::View::id)
            {
                self.retire_closing_resize_view(id);
            }
            barrier.map_or(ResizeCommitAction::None, ResizeCommitAction::Block)
        } else {
            ResizeCommitAction::None
        }
    }

    fn retire_closing_resize_view(&mut self, view_id: ViewId) {
        let presented_order = self.presentation.presented.order().map(<[ViewId]>::to_vec);
        let Some(active) = self
            .presentation
            .active
            .as_mut()
            .and_then(Transition::as_protocol_mut)
        else {
            return;
        };
        // a null-buffer commit ends this member's resize participation
        active.forget(view_id, self.desktop.focused());
        let ready_membership = active
            .target
            .order()
            .iter()
            .copied()
            .filter(|id| !self.desktop.is_closing(*id))
            .collect::<Vec<_>>();
        active.topology_changed =
            presentation_membership_changed(presented_order.as_deref(), &ready_membership);
        if let Some(blocked) = active.stage() {
            self.presentation.release_clients(blocked);
        }
    }

    pub(crate) fn finish_ready_resize_transaction(&mut self) {
        let generation = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .filter(|active| active.is_ready_for_handoff())
            .map(|active| active.generation);
        if let Some(generation) = generation {
            self.complete_resize_transaction(generation, false);
        }
    }

    pub(super) fn handle_close_destroy(
        &mut self,
        surface: &WlSurface,
        close_pointer: Option<Point<f64, Logical>>,
    ) {
        self.begin_close_presentation(surface, false, close_pointer);
    }

    fn begin_close_presentation(
        &mut self,
        surface: &WlSurface,
        block_commit: bool,
        close_pointer: Option<Point<f64, Logical>>,
    ) -> Option<Barrier> {
        let view_id = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(|view| view.id())?;
        let opening = self.take_open_fade_for_close(view_id);
        // A queued workspace move can hide a window that the held scene still draws.
        if !self.held_presentation_contains(view_id) && !self.desktop.is_visible(view_id) {
            debug!(?view_id, "window close has no visible source or target");
            return None;
        }
        if !self
            .presentation_order()
            .any(|candidate| candidate == view_id)
        {
            // an entering view has no image to retain, but its removal still reflows the target
            self.capture_resize_presentation();
            if self.begin_close_reflow(view_id, close_pointer) {
                self.stage_resize_transaction();
            }
            return None;
        }
        self.capture_resize_presentation();
        let source_rank = self
            .presentation_order()
            .position(|candidate| candidate == view_id)?;
        let outer = opening.outer;
        let output_name = self.presented_output_name(view_id).map(str::to_owned)?;
        let held_focus = self
            .presented_focus()
            .unwrap_or_else(|| self.desktop.focused())
            == Some(view_id);
        let special = self.presented_is_special(view_id);
        let block_out = self.view_block_out(view_id);
        let captured = self.capture_closing_visuals(view_id, &output_name, &opening)?;
        let close_spec = self.animations.window_close();
        let selected = if self.window_lifecycle_animations_enabled() && close_spec.enabled() {
            let selected = self.view_animation_spec(
                view_id,
                sweets_config::WindowAnimationFamily::Close,
                close_spec,
            );
            if selected.is_none() && !close_spec.duration().is_zero() {
                debug!(id = ?view_id, "window closing skipped because a window rule turned its animations off");
            }
            selected
        } else {
            None
        };
        let fade_spec =
            selected.map(|(spec, _)| self.resolve_visibility(spec, outer, &output_name, view_id));
        let generation = self.next_generation();

        if !self.begin_close_reflow(view_id, close_pointer) {
            self.finish_resize_transactions();
            return None;
        }
        if let Some(resolved) = fade_spec {
            let spec = resolved.spec();
            // a resolved direction cannot say where it came from, and a report
            // is usually about a window leaving toward an edge nobody named
            tracing::debug!(
                id = ?view_id,
                output = output_name,
                generation = generation.get(),
                rule_style = selected.is_some_and(|(_, from_rule)| from_rule),
                effect = spec.effect().name(),
                slide_fades = spec.slide_fades(),
                direction = resolved.direction().name(),
                origin = resolved.resolution().name("slot"),
                distance = resolved.distance().value(),
                distance_origin = spec.distance().kind(),
                "started a window closing"
            );
        }

        let client = block_commit.then(|| surface.client()).flatten();
        let begin_transaction = !self.presentation.is_active();
        let barrier = self.presentation.queue_latest_with_blocker(client);
        self.presentation
            .outgoing
            .push(super::OutgoingPresentation::new(
                view_id,
                output_name,
                super::OutgoingKind::Closing { held_focus },
                Some(barrier.clone()),
                source_rank,
                special,
                captured,
                super::transition::visibility::WindowVisibilityFade::held_at(
                    generation,
                    outer,
                    fade_spec,
                    opening.visibility,
                )
                .with_transform_overshoot(),
                block_out,
                smithay::backend::renderer::element::Id::new(),
            ));
        if begin_transaction {
            self.begin_resize_transaction();
        }
        if barrier.is_signaled() {
            self.handoff_close_presentations(&barrier);
            trace!(
                ?view_id,
                "close presentation completed without an asynchronous hold"
            );
            return None;
        }
        debug!(
            ?view_id,
            "holding closing presentation for workspace reflow"
        );
        Some(barrier)
    }

    pub(super) fn capture_closing_visuals(
        &mut self,
        view_id: ViewId,
        output_name: &str,
        opening: &super::transition::open::OpenCloseHandoff,
    ) -> Option<CapturedVisuals> {
        let index = self.views.iter().position(|view| view.id() == view_id)?;
        let appearance = self.presented_appearance(&self.views[index]);
        let visually_focused = self.visually_focused_view();
        let root_scene = SceneSurface {
            snapshot_opacity: None,
            surface: self.views[index].root_surface().clone(),
            location: self.views[index].surface_location(opening.content),
            clip: Some(Rectangle::new(
                opening.content.location.into(),
                opening.content.size.into(),
            )),
            visibility: None,
            output_name: output_name.to_owned(),
            image: SceneViewImage::Refresh(view_id.into()),
            damage_policy: if self.views[index].is_x11() {
                SurfaceDamagePolicy::FullOnFractionalScale
            } else {
                SurfaceDamagePolicy::Tracked
            },
            rounding: self.scene_rounding(appearance.corner_radius(), opening.content),
            border_ring: None,
            opacity: appearance.opacity(),
            protocol_blur: self.protocol_blur_for_appearance(appearance),
            optimized_blur_source: false,
            exclusive_output: false,
            special: self.presented_is_special(view_id),
        };
        let mut effects = root_scene.retained_protocol_blurs();
        if effects.is_empty()
            && let Some(effect) =
                self.scene_blur_for_view(index, opening.content, appearance, output_name)
        {
            effects.push(effect);
        }
        for effect in &mut effects {
            effect.alpha *= opening.alpha;
            super::hit_test::project_window_blur(
                effect,
                opening.anchor,
                opening.scale,
                opening.offset,
            );
        }
        // The shadow keeps the image's captured appearance after its owner disappears.
        let shadow = self
            .scene_shadow_for_view(
                index,
                opening.outer,
                opening.content,
                appearance.corner_radius(),
                appearance,
                output_name,
                visually_focused,
            )
            .map(|mut shadow| {
                shadow.id = smithay::backend::renderer::element::Id::new();
                shadow.fill = shadow.fill.scaled(opening.alpha);
                super::hit_test::project_window_shadow(
                    &mut shadow,
                    opening.anchor,
                    opening.scale,
                    opening.offset,
                );
                shadow
            });
        let dim_around = self.view_dim_around(
            view_id,
            appearance,
            output_name,
            self.presented_is_special(view_id),
        );
        let tabs = self.capture_tab_elements(view_id, output_name, opening);
        let overview_tile = self
            .presented_overview()
            .and_then(|tiles| tiles.into_iter().find(|tile| tile.views.contains(&view_id)))
            .map(|tile| super::overview::OverviewDeparture {
                output_name: tile.output_name,
                workspace: tile.workspace,
                projection: tile.projection,
            });
        Some(CapturedVisuals {
            overview_tile,
            tabs,
            effects,
            shadow,
            dim_around,
        })
    }

    /// pairs an unchanged output apply with the drain without flushing queued configures
    pub(crate) fn release_idle_output_presentation(&mut self) {
        if !self.presentation.holds_configures() {
            self.finish_resize_transactions();
        }
    }

    pub(super) fn finish_resize_transactions(&mut self) {
        if self.presentation.is_active() {
            return;
        }
        self.audit_settled_presentation(SweepKind::Drain);
        if self.presentation.deferred_configure {
            self.presentation.deferred_configure = false;
            self.sync_toplevel_configures_now();
        }
        if self.presentation.overview.is_none()
            && held_transaction_chain_is_idle(
                self.presentation.queued,
                self.direct_manipulation_is_active(),
            )
        {
            self.clear_presented_targets();
            self.presentation.interactive_resize_pending = false;
        }
        if !self.presentation.queued && self.resume_ownerless_motions() {
            self.presentation_redraw = true;
        }
    }

    /// preserve source pixels even when a transparent root still covers its old slot
    pub(in crate::shell) fn holds_resize_source(&self, view_id: ViewId) -> bool {
        self.presentation.presented.is_held()
            && self
                .presentation
                .presented
                .view(view_id)
                .is_some_and(|held| {
                    self.desktop
                        .content_target(view_id)
                        .is_some_and(|target| target.size != held.target().1.size)
                })
    }

    /// keeps committed sizes from replacing a newer configure target
    pub(super) fn resize_request_owns_size(&self, view_id: ViewId) -> bool {
        let Some(view) = self.views.iter().find(|view| view.id() == view_id) else {
            return false;
        };
        if self.presentation.queued
            && self
                .desktop
                .content_target(view_id)
                .is_some_and(|target| Some(target.size) != view.configured_content_size())
        {
            return true;
        }
        self.presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .is_some_and(|round| {
                round.pacing_participants().any(|participant| {
                    participant.view_id == view_id
                        && !view
                            .applied_commit_evidence()
                            .is_some_and(|evidence| participant.is_ready(evidence))
                })
            })
    }

    /// the active round and this view's part in it, which is what tells a
    /// coverage warning's causes apart
    pub(super) fn coverage_context(&self, view_id: ViewId) -> CoverageContext {
        let round = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol);
        let (role, fence) = round.map_or(("none", None), |round| round.role_of(view_id));
        CoverageContext {
            round: round.map(|round| round.generation),
            role,
            fence,
            applied: self
                .views
                .iter()
                .find(|view| view.id() == view_id)
                .and_then(super::View::applied_commit_evidence),
            interactive_resize: self.interactive_resize_is_active(),
        }
    }

    fn interactive_resize_is_active(&self) -> bool {
        self.tiled_resize.is_some() || self.floating_resize.is_some()
    }

    fn direct_manipulation_is_active(&self) -> bool {
        self.interactive_resize_is_active() || self.desktop.move_overlay().is_some()
    }

    pub(crate) fn handle_resize_pre_commit(&mut self, surface: &WlSurface) -> ResizeCommitAction {
        let Some(view_index) = self
            .views
            .iter()
            .position(|view| view.root_surface() == surface)
        else {
            return ResizeCommitAction::None;
        };
        let view_id = self.views[view_index].id();
        let is_x11 = self.views[view_index].is_x11();
        if has_pending_buffer_removal(surface) {
            return ResizeCommitAction::None;
        }
        let Some(evidence) = self.views[view_index].pending_commit_evidence() else {
            return ResizeCommitAction::None;
        };
        let held = self
            .presented_target(view_id)
            .map(|(_, content)| content.size);
        let (generation, blocked) = {
            let Some(active) = self
                .presentation
                .active
                .as_mut()
                .and_then(Transition::as_protocol_mut)
            else {
                return ResizeCommitAction::None;
            };
            let Some(fence) = active.satisfy_pending(view_id, evidence) else {
                let (role, required) = active.role_of(view_id);
                if role != "waiting" {
                    return ResizeCommitAction::None;
                }
                // applied at once, because holding it would stall a client that
                // waits for this frame before drawing the one the round needs;
                // `fills_held = false` is a frame that leaves a strip
                let fills_held = held
                    .is_none_or(|size| super::view::content_covers(size, evidence.content_size()));
                debug!(
                    ?view_id,
                    generation = active.generation,
                    ?evidence,
                    ?required,
                    ?held,
                    fills_held,
                    "resize transaction commit does not cover its target yet"
                );
                return ResizeCommitAction::None;
            };
            trace!(
                ?view_id,
                required = ?fence,
                committed = ?evidence,
                remaining = active.waiting_len(),
                generation = active.generation,
                "resize transaction participant is ready"
            );
            debug!(
                target: "sweets::transaction_timing",
                ?view_id,
                generation = active.generation,
                required = ?fence,
                "transaction buffer ready"
            );
            if !active.waiting_is_empty() {
                if is_x11 {
                    // every X11 root belongs to the same Wayland client
                    return ResizeCommitAction::None;
                }
                if let Some(client) = surface.client() {
                    active.blocked_clients.record(client);
                }
                return ResizeCommitAction::Block(active.barrier.clone());
            }
            let generation = active.generation;
            let Some(blocked) = active.stage() else {
                return ResizeCommitAction::None;
            };
            (generation, blocked)
        };
        self.presentation.release_clients(blocked);
        trace!(
            generation,
            applying = self
                .presentation
                .active
                .as_ref()
                .and_then(Transition::as_protocol)
                .map_or(0, ProtocolTransition::applying_len),
            "staged synchronized resize transaction"
        );
        ResizeCommitAction::None
    }

    pub(super) fn handle_resize_applied_commit(&mut self, view_id: ViewId) {
        let Some(evidence) = self
            .views
            .iter()
            .find(|view| view.id() == view_id)
            .and_then(super::View::applied_commit_evidence)
        else {
            return;
        };
        let generation = {
            let Some(active) = self
                .presentation
                .active
                .as_mut()
                .and_then(Transition::as_protocol_mut)
            else {
                return;
            };
            if !active.retire_applied(view_id, evidence) {
                return;
            }
            debug!(
                target: "sweets::transaction_timing",
                ?view_id,
                generation = active.generation,
                ?evidence,
                "transaction buffer applied"
            );
            if !active.is_ready_for_handoff() {
                return;
            }
            active.generation
        };
        self.complete_resize_transaction(generation, false);
    }

    pub(crate) fn take_resize_transaction_timer_update(&mut self) -> ResizeTransactionTimerUpdate {
        self.presentation.take_timer_update()
    }

    pub(crate) fn handle_resize_transaction_timeout(&mut self, generation: u64) {
        let current = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .map(|active| active.generation);
        if current == Some(generation) {
            self.complete_resize_transaction(generation, true);
        }
    }

    pub(crate) fn take_released_resize_clients(&mut self) -> Vec<Client> {
        self.presentation.take_released_clients()
    }

    pub(crate) fn resize_transaction_paces_surface_on_output(
        &self,
        surface: &WlSurface,
        output_name: &str,
    ) -> bool {
        let Some(active) = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
        else {
            return false;
        };
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return false;
        };
        paces_output(
            active
                .pacing_participants()
                .any(|participant| participant.view_id == view.id()),
            self.presentation
                .presented
                .view(view.id())
                .map(super::transaction::scene::PresentedView::output_name),
            active.target_output(view.id()),
            output_name,
        )
    }

    pub(crate) fn resize_transaction_pacing_surfaces(&self, output_name: &str) -> Vec<WlSurface> {
        let Some(active) = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
        else {
            return Vec::new();
        };
        active
            .pacing_participants()
            .filter_map(|participant| {
                let view = self
                    .views
                    .iter()
                    .find(|view| view.id() == participant.view_id)?;
                paces_output(
                    true,
                    self.presentation
                        .presented
                        .view(participant.view_id)
                        .map(scene::PresentedView::output_name),
                    active.target_output(participant.view_id),
                    output_name,
                )
                .then(|| view.root_surface().clone())
            })
            .collect()
    }

    pub(crate) fn resize_transaction_paces_output(&self, output_name: &str) -> bool {
        let Some(active) = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
        else {
            return false;
        };
        active.pacing_participants().any(|participant| {
            self.views
                .iter()
                .find(|view| view.id() == participant.view_id)
                .is_some_and(|_| {
                    paces_output(
                        true,
                        self.presentation
                            .presented
                            .view(participant.view_id)
                            .map(scene::PresentedView::output_name),
                        active.target_output(participant.view_id),
                        output_name,
                    )
                })
        })
    }

    pub(super) fn forget_resize_view(&mut self, view_id: ViewId) {
        self.forget_audited_view(view_id);
        let current_focus = self.desktop.focused();
        self.presentation.presented.forget(view_id, current_focus);
        self.prune_relayout_batch();
        let presented_order = self.presentation.presented.order().map(<[ViewId]>::to_vec);
        let Some(active) = self
            .presentation
            .active
            .as_mut()
            .and_then(Transition::as_protocol_mut)
        else {
            return;
        };
        active.forget(view_id, current_focus);
        let ready_membership = active
            .target
            .order()
            .iter()
            .copied()
            .filter(|id| !self.desktop.is_closing(*id))
            .collect::<Vec<_>>();
        active.topology_changed =
            presentation_membership_changed(presented_order.as_deref(), &ready_membership);
        if active.waiting_is_empty() && active.applying_len() == 0 {
            let generation = active.generation;
            self.complete_resize_transaction(generation, false);
        }
    }

    /// records where a transformed transition last drew this view, before that
    /// transition is retired and the rectangle is lost with it
    pub(super) fn record_motion_endpoint(
        &mut self,
        view_id: ViewId,
        outer: LayoutRect,
        content: LayoutRect,
    ) {
        let Some(output_name) = self
            .presented_output_name(view_id)
            .or_else(|| self.desktop.output_name_for_view(view_id))
            .map(str::to_owned)
        else {
            return;
        };
        let Some(appearance) = self.current_presented_appearance(view_id, outer) else {
            return;
        };
        let output_exclusive = self.view_presentation_is_output_confined(view_id);
        self.presentation.presented.set_view(
            view_id,
            (outer, content),
            output_name,
            output_exclusive,
            appearance,
            self.presented_tab_bar(view_id),
        );
    }

    pub(super) fn record_presented_drawn(
        &mut self,
        view_id: ViewId,
        drawn: super::transition::resize::ResizeGeometry,
    ) {
        self.presentation
            .presented
            .set_view_drawn(view_id, Some(drawn));
    }

    /// where a transformed transition last drew this view, recorded before it
    /// was retired so a later freeze holds the image rather than the slot
    pub(super) fn presented_drawn(
        &self,
        view_id: ViewId,
    ) -> Option<super::transition::resize::ResizeGeometry> {
        self.presentation
            .presented
            .view(view_id)
            .and_then(super::transaction::scene::PresentedView::drawn)
    }

    fn retainable_presentation(&self, view_id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        let (outer, content) = self.presented_target(view_id)?;
        let committed = self
            .views
            .iter()
            .find(|view| view.id() == view_id)?
            .committed_size();
        super::audit::covers(content.size, committed).then_some((outer, content))
    }

    pub(super) fn presented_target(&self, view_id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        let view = self.views.iter().find(|view| view.id() == view_id)?;
        let logical = || {
            Some((
                self.desktop.target(view_id)?,
                self.desktop.content_target(view_id)?,
            ))
        };
        let move_overlay = (self.desktop.move_overlay() == Some(view_id))
            .then(logical)
            .flatten();
        let held = self
            .presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::target);
        let _ = view;
        select_presented_target(move_overlay, held, logical())
    }

    pub(super) fn set_presented_view(
        &mut self,
        view_id: ViewId,
        outer: LayoutRect,
        content: LayoutRect,
        output_name: String,
        output_exclusive: bool,
        appearance: super::appearance::PresentedAppearance,
    ) {
        self.presentation.presented.set_view(
            view_id,
            (outer, content),
            output_name,
            output_exclusive,
            appearance,
            self.presented_tab_bar(view_id),
        );
    }

    /// restyles a held view without disturbing its geometry or the round
    pub(super) fn replace_presented_appearance_decision(
        &mut self,
        view_id: ViewId,
        decision: super::appearance::AppearanceDecision,
        opacity: sweets_config::ViewOpacity,
        dim: sweets_config::ViewDim,
    ) {
        self.presentation
            .presented
            .replace_appearance_decision(view_id, decision, opacity, dim);
    }

    pub(super) fn replace_presented_appearance_blur(
        &mut self,
        view_id: ViewId,
        blur: sweets_config::BlurConfig,
        blur_epoch: u64,
    ) {
        self.presentation
            .presented
            .replace_appearance_blur(view_id, blur, blur_epoch);
    }

    pub(super) fn replace_presented_appearance_shadow(
        &mut self,
        view_id: ViewId,
        shadow: Option<sweets_config::ShadowConfig>,
    ) {
        self.presentation
            .presented
            .replace_appearance_shadow(view_id, shadow);
    }

    /// the held geometry for one view, without the live fallbacks that
    /// [`Self::presented_target`] applies
    pub(super) fn presented_view_target(
        &self,
        view_id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect)> {
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::target)
    }

    pub(super) fn presented_appearance_for(
        &self,
        view_id: ViewId,
    ) -> Option<super::appearance::PresentedAppearance> {
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::appearance)
    }

    pub(super) fn presented_view_output_exclusive(&self, view_id: ViewId) -> Option<bool> {
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::output_exclusive)
    }

    pub(super) fn presented_output_name(&self, view_id: ViewId) -> Option<&str> {
        self.views.iter().find(|view| view.id() == view_id)?;
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::output_name)
            .or_else(|| self.desktop.output_name_for_view(view_id))
    }

    pub(super) fn presentation_order(&self) -> std::vec::IntoIter<ViewId> {
        let order = if let Some(presented) = self.presentation.presented.order() {
            presented.to_vec()
        } else if let Some(relayout) = self.relayout_presentation_order() {
            relayout
        } else {
            self.desktop.stacking_top_to_bottom().collect()
        };
        // a moving root can intersect a different output before ownership changes
        // its source output's discovery position must not decide destination stacking
        move_overlay_order(order.into_iter(), self.desktop.move_overlay())
            .collect::<Vec<_>>()
            .into_iter()
    }

    pub(super) fn held_presentation_contains(&self, id: ViewId) -> bool {
        self.presentation
            .presented
            .order()
            .is_some_and(|order| order.contains(&id))
    }

    pub(super) fn presented_cover_state(&self) -> Option<&[PresentedCover]> {
        self.presentation.presented.covers()
    }

    pub(super) fn presented_focus(&self) -> Option<Option<ViewId>> {
        self.presentation.presented.focus()
    }

    pub(super) fn presented_is_special(&self, view_id: ViewId) -> bool {
        self.special_workspace_transition_contains(view_id)
            || self
                .presentation
                .presented
                .is_special(view_id)
                .unwrap_or_else(|| self.desktop.special_workspace_contains(view_id))
    }

    pub(super) fn presented_special_output(&self) -> Option<(&str, LayoutRect)> {
        if let Some(presentation) = self.special_workspace_transition_output() {
            return Some(presentation);
        }
        if let Some(overlay) = self.presentation.presented.special_overlay() {
            return overlay
                .map(|presentation| (presentation.output_name.as_str(), presentation.bounds));
        }
        self.desktop.special_workspace_output()
    }

    pub(in crate::shell) fn settled_overview(
        &self,
    ) -> Option<&crate::shell::overview::OverviewPresentation> {
        self.presentation.presented.settled_overview.as_ref()
    }

    pub(in crate::shell) fn retain_settled_overview(
        &mut self,
        tiles: Option<crate::shell::overview::OverviewPresentation>,
    ) {
        self.presentation.presented.settled_overview = tiles;
        self.presentation.presented.accept_overview();
    }

    pub(in crate::shell) fn clear_settled_overview(&mut self) {
        self.presentation.presented.settled_overview = None;
    }

    pub(in crate::shell) fn presented_overview_is_open(&self) -> bool {
        if self.presentation.overview.is_some() {
            return true;
        }
        self.presentation
            .presented
            .overview()
            .map(|overview| overview.is_some())
            .unwrap_or_else(|| self.overview_open())
    }

    pub(in crate::shell) fn presented_overview_has_viewport(&self) -> bool {
        let tiles = self
            .presentation
            .overview
            .as_ref()
            .map(|motion| &motion.grid)
            .or_else(|| self.presentation.presented.overview().flatten());
        tiles.is_some_and(|tiles| tiles.iter().any(|tile| tile.projection.viewport.is_some()))
    }

    pub(in crate::shell) fn retained_overview_ghost_projection(
        &self,
        id: ViewId,
    ) -> Option<crate::desktop::overview::TileProjection> {
        self.presentation
            .presented
            .overview_ghost()
            .filter(|(view, _)| *view == id)
            .map(|(_, projection)| projection)
    }

    pub(in crate::shell) fn retain_overview_drag_sample(
        &mut self,
        view: ViewId,
        output: &str,
        workspace: crate::desktop::WorkspaceId,
    ) {
        self.presentation
            .presented
            .retain_overview_drag(view, output, workspace);
    }

    pub(in crate::shell) fn presented_overview(
        &self,
    ) -> Option<crate::shell::overview::OverviewPresentation> {
        let mut tiles = if let Some(transition) = &self.presentation.overview {
            Some(transition.tiles(false))
        } else {
            self.presentation
                .presented
                .overview()
                .map(|overview| overview.map(|overview| self.reanchor_overview(overview)))
                .unwrap_or_else(|| self.current_overview_presentation())
        }?;
        self.project_overview_drag(&mut tiles);
        Some(tiles)
    }

    fn current_special_presentation(&self) -> Option<SpecialPresentation> {
        self.desktop
            .special_workspace_output()
            .map(|(output_name, bounds)| SpecialPresentation {
                output_name: output_name.to_owned(),
                bounds,
            })
    }

    fn begin_resize_transaction(&mut self) {
        let layout_reposition = std::mem::take(&mut self.pending_layout_reposition);
        let keyboard_output_moves =
            std::mem::take(&mut self.presentation.pending_keyboard_output_moves);
        let queued_barrier = self.presentation.queued_barrier.take();
        let queued_blocked_clients = std::mem::take(&mut self.presentation.queued_blocked_clients);
        let presented_order = self.presentation.presented.order().map(<[ViewId]>::to_vec);
        let targets = self
            .views
            .iter()
            .filter_map(|view| {
                let id = view.id();
                if self.desktop.is_closing(id) {
                    return None;
                }
                let preview = self.workspace_preview_target(id);
                let (outer, content, output) = preview.or_else(|| {
                    Some((
                        self.desktop.target(id)?,
                        self.desktop.content_target(id)?,
                        self.desktop.output_name_for_view(id)?,
                    ))
                })?;
                let target = PresentedTarget {
                    tabs: self.desktop.tab_bar(id),
                    outer,
                    content,
                    output_name: output.to_owned(),
                    confined: preview.is_some() || self.desktop.presentation_is_output_confined(id),
                    maximized_to_edges: self.desktop.is_maximized_to_edges(id),
                };
                // equal geometry is not sufficient when a hidden view re-enters
                let held = self.presentation.presented.view(id);
                let fragment_entering =
                    self.view_is_drawn(id, true) && !self.view_is_drawn(id, false);
                let entering_presentation = fragment_entering
                    || presented_order
                        .as_deref()
                        .is_some_and(|order| !order.contains(&id))
                    || (self.desktop.is_visible(id)
                        && held.is_some_and(|held| {
                            held.output_exclusive()
                                && !self
                                    .desktop
                                    .output_meets(held.output_name(), held.target().0)
                        }));
                let presented = held
                    .map(scene::PresentedView::target)
                    .or_else(|| entering_presentation.then_some((target.outer, target.content)))?;
                let presented_output = held
                    .map(scene::PresentedView::output_name)
                    .unwrap_or(target.output_name.as_str());
                let stale_configure = view.opening_configure_pending()
                    || ((preview.is_some() || self.view_is_drawn(id, true))
                        && configure_is_stale(
                            entering_presentation,
                            view.configured_content_size(),
                            protocol_target_size(view.is_x11(), presented.1, target.content),
                        ));
                (presented != (target.outer, target.content)
                    || presented_output != target.output_name
                    || held.is_some_and(|held| {
                        held.appearance().maximized_to_edges() != target.maximized_to_edges
                            || tab_bar_changed_edge(held.tabs(), target.tabs.as_ref())
                    })
                    || entering_presentation
                    || stale_configure)
                    .then_some((
                        id,
                        target,
                        presented,
                        entering_presentation,
                        stale_configure,
                    ))
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            debug!("relayout skipped because no view diverges from the held presentation");
            let source_order = self.presentation_order().collect::<Vec<_>>();
            let target_order = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
            self.presentation.queued = false;
            let barrier = queued_barrier.unwrap_or_else(|| Barrier::new(false));
            barrier.signal();
            self.presentation.release_clients(queued_blocked_clients);
            let workspace = self.handoff_workspace_transitions(&source_order, &target_order, false);
            self.handoff_close_presentations(&barrier);
            // An empty target set still replaces the captured relayout. Its
            // hidden members must not resume after their outgoing images retire.
            self.settle_window_relayout();
            match workspace {
                super::transition::ownership::WorkspaceHandoff::Numbered => {
                    self.settle_window_open_fades();
                }
                super::transition::ownership::WorkspaceHandoff::Special => {}
                super::transition::ownership::WorkspaceHandoff::None => {
                    self.begin_ready_open_fades(&source_order, &target_order, true, &barrier);
                }
            }
            self.finish_resize_transactions();
            self.flush_deferred_x11_configures();
            return;
        }

        let mut waiting = Vec::new();
        let mut unfenced = Vec::new();
        for (view_id, target, presented, entering_presentation, stale_configure) in &targets {
            let view = self.views.iter().find(|view| view.id() == *view_id);
            let committed_size = view.and_then(|view| view.committed_size());
            let x11_protocol_target = view
                .filter(|view| view.is_x11())
                .map(|_| x11_covering_target(presented.1, target.content));
            let visible = self.view_is_drawn(*view_id, true)
                || self.workspace_preview_target(*view_id).is_some();
            let opening_configure_pending = self
                .views
                .iter_mut()
                .find(|view| view.id() == *view_id)
                .and_then(|view| {
                    if visible {
                        // wake the destination before sending a configure that can require a buffer
                        view.set_xdg_suspended(false);
                    }
                    view.take_opening_configure()
                })
                .is_some();
            let required_size = x11_protocol_target
                .map(|target| target.size)
                .unwrap_or(target.content.size);
            // a stale configure is a size change from the client's point of
            // view even when the held presentation already matches the target
            let size_changed = presented.1.size != target.content.size || *stale_configure;
            let mut emission = self.sync_toplevel_configure_to_with_x11_target(
                *view_id,
                Some(target.content),
                x11_protocol_target,
            );
            if emission.is_none()
                && (opening_configure_pending
                    || requires_configure_resend(
                        *entering_presentation,
                        size_changed,
                        target.content.size,
                        committed_size,
                    ))
            {
                emission = self
                    .views
                    .iter()
                    .find(|view| view.id() == *view_id)
                    .and_then(|view| view.resend_configure());
            }
            if let Some(emission) = emission {
                debug!(
                    target: "sweets::transaction_timing",
                    ?view_id,
                    ?emission,
                    ?required_size,
                    "transaction configure emitted"
                );
            }
            // destination outside the visible presentation cannot answer a fence
            if !visible {
                unfenced.push(*view_id);
            }
            if let Some(emission) = emission
                && visible
                && emission.requires_fence(
                    size_changed,
                    *entering_presentation,
                    target.content.size,
                    committed_size,
                )
            {
                waiting.push(ConfigureParticipant {
                    view_id: *view_id,
                    fence: emission.fence(required_size),
                });
            }
        }

        let order = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let ready_membership = order
            .iter()
            .copied()
            .filter(|id| !self.desktop.is_closing(*id))
            .collect::<Vec<_>>();
        let topology_changed =
            presentation_membership_changed(presented_order.as_deref(), &ready_membership);
        // A queued request can reveal these windows again before this round hands off.
        let hidden_departures = presented_order
            .iter()
            .flatten()
            .copied()
            .filter(|id| {
                !order.contains(id)
                    && self.desktop.is_mapped(*id)
                    && !self.desktop.is_closing(*id)
                    && !self.desktop.is_minimized(*id)
                    && self
                        .desktop
                        .workspace_for_view(*id)
                        .and_then(crate::desktop::WorkspaceRef::numbered)
                        .is_some()
                    && self.desktop.output_name_for_view(*id).is_none()
            })
            .collect();
        let covers = self.presented_covers(&order);
        let generation = self.presentation.next_generation();
        let active = ProtocolTransition {
            generation,
            barrier: queued_barrier.unwrap_or_else(|| Barrier::new(false)),
            topology_changed,
            hidden_departures,
            targets: targets
                .into_iter()
                .map(|(view_id, target, ..)| (view_id, target))
                .collect(),
            target: scene::TargetMembership::new(
                order,
                self.desktop.focused(),
                covers,
                self.desktop
                    .stacking_top_to_bottom()
                    .filter(|id| self.desktop.special_workspace_contains(*id))
                    .collect(),
                self.current_special_presentation(),
                self.current_overview_presentation(),
            ),
            waiting,
            applying: Vec::new(),
            unfenced,
            staged: false,
            blocked_clients: queued_blocked_clients,
            layout_reposition,
            keyboard_output_moves,
        };
        let waiting = active.waiting_len();
        self.presentation.active = Some(Transition::Protocol(active));
        self.presentation.queued = false;
        if waiting == 0 {
            self.complete_resize_transaction(generation, false);
            return;
        }

        self.presentation.timer_update = ResizeTransactionTimerUpdate::Schedule {
            generation,
            delay: RESIZE_TRANSACTION_TIMEOUT,
        };
        trace!(
            generation,
            waiting, "started synchronized resize transaction"
        );
    }

    fn complete_resize_transaction(&mut self, generation: u64, timed_out: bool) {
        let Some(Transition::Protocol(active)) = self.presentation.active.take() else {
            return;
        };
        if active.generation != generation {
            self.presentation.active = Some(Transition::Protocol(active));
            return;
        }

        let queued_completion = self.presentation.queued;
        let interactive_resize = interactive_resize_completion(
            self.interactive_resize_is_active(),
            self.presentation.interactive_resize_pending,
        );
        let direct_manipulation = direct_manipulation_completion(
            interactive_resize,
            self.desktop.move_overlay().is_some()
                || active.layout_reposition
                    == super::relayout::LayoutRepositionPolicy::DirectManipulation,
        );
        if timed_out {
            self.log_resize_transaction_timeout(&active);
        }
        let ready = active.is_ready_for_handoff();
        // ready round cannot replace the re-anchored scene with a departed output
        let departed_output = active
            .targets
            .iter()
            .map(|(_, target)| target.output_name.as_str())
            .find(|output| self.desktop.output_bounds(output).is_none());
        if departed_output.is_some()
            || should_skip_superseded_completion(queued_completion, direct_manipulation, ready)
        {
            let next_barrier = self.presentation.queue_latest_with_blocker(None);
            self.rebind_outgoing_presentations(&active.barrier, &next_barrier);
            debug!(
                generation,
                members = active.targets.len(),
                ?departed_output,
                "skipped publishing a superseded resize round"
            );
            active.barrier.signal();
            self.presentation.release_clients(active.blocked_clients);
            self.presentation.timer_update = ResizeTransactionTimerUpdate::Cancel;
            self.resume_queued_resize_transaction();
            return;
        }
        let source_order = self.presentation_order().collect::<Vec<_>>();
        let target_order = active.target.order().to_vec();
        let source_covers = self
            .presentation
            .presented
            .covers()
            .map(<[PresentedCover]>::to_vec)
            .unwrap_or_default();
        let target_covers = &active.target.covers;
        let recomposing = recomposing_views(&source_covers, target_covers);
        let mut tab_edge_changed = false;
        let candidates = active
            .targets
            .iter()
            .filter_map(|(view_id, target)| {
                let opening = self.open_accepted_presentation(*view_id);
                let (source_outer, source_content) = self.presented_target(*view_id)?;
                let keyboard_move = active
                    .keyboard_output_moves
                    .get(view_id)
                    .filter(|movement| movement.destination == target.output_name);
                let source_output = keyboard_move
                    .map(|movement| movement.source.as_str())
                    .or_else(|| self.presented_output_name(*view_id))?
                    .to_owned();
                let view = self.views.iter().find(|view| view.id() == *view_id)?;
                let source_bar = self.presented_tab_bar(*view_id);
                let tab_source = target
                    .tabs
                    .as_ref()
                    .and_then(|bar| self.tab_motion_source(*view_id, bar, &source_order));
                let carrier_bar =
                    tab_source.and_then(|source| self.presented_tab_bar(source.carrier));
                tab_edge_changed |= tab_bar_changed_edge(
                    carrier_bar.as_ref().or(source_bar.as_ref()),
                    target.tabs.as_ref(),
                );
                let residual = opening.map_or_else(
                    || self.resize_accepted_residual(*view_id),
                    |opening| Some(opening.residual),
                );
                let source_visual = self.resize_accepted_visual(*view_id).unwrap_or_else(|| {
                    super::transition::resize::ResizeVisual::from(self.presented_appearance(view))
                        .with_tab_bar(source_bar.is_some())
                });
                let source_visual = opening.map_or(source_visual, |opening| {
                    source_visual.during_opening(opening.fade, opening.scale)
                });
                let target_appearance = self.target_appearance(
                    *view_id,
                    target.outer,
                    target_covers
                        .iter()
                        .any(|cover| cover.view == *view_id && cover.kind == CoverKind::Fullscreen),
                    target.maximized_to_edges,
                )?;
                let mut candidate = ReadyRelayoutCandidate {
                    id: *view_id,
                    source_outer,
                    source_content,
                    source_output,
                    keyboard_crossing: keyboard_move.is_some(),
                    source_visual,
                    target_output: target.output_name.clone(),
                    target_outer: target.outer,
                    target_content: target.content,
                    target_visual: super::transition::resize::ResizeVisual::from(target_appearance)
                        .with_tab_bar(target.tabs.is_some()),
                    residual,
                    recomposes: recomposing.contains(view_id),
                    outgoing_tabs: matches!(
                        active.layout_reposition,
                        super::relayout::LayoutRepositionPolicy::TabbedColumn { .. }
                    )
                    .then_some(source_bar)
                    .flatten()
                    .filter(|_| target.tabs.is_none()),
                    tab_source,
                    tab_visibility: None,
                };
                self.apply_column_tab_transition(
                    &mut candidate,
                    &active.layout_reposition,
                    &source_order,
                    &target_order,
                );
                Some(candidate)
            })
            .collect::<Vec<_>>();
        let superseded_openings = candidates
            .iter()
            .filter(|candidate| candidate.changes_geometry())
            .map(|candidate| candidate.id)
            .collect::<Vec<_>>();
        for view in &mut self.views {
            if superseded_openings.contains(&view.id()) {
                view.open = None;
            }
        }
        let source_cover = workspace_cover_views(&source_covers);
        let target_cover = workspace_cover_views(target_covers);
        let workspace_cover = workspace_cover_retention(
            &source_order,
            &target_order,
            &source_cover,
            &target_cover,
            |first, second| {
                self.desktop.workspace_for_view(first) == self.desktop.workspace_for_view(second)
            },
            |id| {
                !active.hidden_departures.contains(&id)
                    && self.desktop.is_mapped(id)
                    && !self.desktop.is_closing(id)
                    && !self.desktop.is_minimized(id)
                    && self.views.iter().any(|view| view.id() == id)
            },
            |id| self.presented_target(id),
        );
        let detached_closing = self
            .outgoing_of(super::OutgoingKind::is_closing)
            .filter(|closing| closing.barrier_is(&active.barrier))
            .map(super::OutgoingPresentation::view_id)
            .collect::<Vec<_>>();
        let detached_minimizing = self.detached_minimize_removals(&active.barrier);
        let removal_topology_covered = covered_detached_topology_removal(
            &source_order,
            &target_order,
            [
                &detached_closing,
                &detached_minimizing,
                &active.hidden_departures,
            ],
        );
        active.barrier.signal();
        let scene::TargetMembership {
            order,
            focus,
            covers,
            special,
            special_overlay,
            overview,
        } = active.target;
        let order = without_departed(order, &detached_closing);
        self.presentation
            .presented
            .hold(order, focus, covers, special, special_overlay, overview);
        let unfenced_off_output = active
            .targets
            .iter()
            .filter(|(view_id, target)| {
                active.unfenced.contains(view_id)
                    && (!self.desktop.output_meets(&target.output_name, target.outer)
                        || !self.view_is_drawn(*view_id, true))
            })
            .map(|(view_id, _)| *view_id)
            .collect::<Vec<_>>();
        for (view_id, target) in active.targets {
            let appearance = self.target_appearance(
                view_id,
                target.outer,
                self.visually_fullscreen(view_id),
                target.maximized_to_edges,
            );
            if self.views.iter().any(|view| view.id() == view_id)
                && let Some(appearance) = appearance
            {
                self.presentation.presented.set_view(
                    view_id,
                    (target.outer, target.content),
                    target.output_name,
                    target.confined,
                    appearance,
                    target.tabs,
                );
            }
        }
        let workspace = self.handoff_workspace_transitions(&source_order, &target_order, timed_out);
        self.handoff_close_presentations(&active.barrier);
        let workspace_animation = workspace != super::transition::ownership::WorkspaceHandoff::None;
        let opening_topology = match workspace {
            super::transition::ownership::WorkspaceHandoff::Numbered => {
                self.settle_window_relayout();
                self.settle_window_open_fades();
                false
            }
            super::transition::ownership::WorkspaceHandoff::Special => {
                self.settle_window_relayout();
                false
            }
            super::transition::ownership::WorkspaceHandoff::None => self.begin_ready_open_fades(
                &source_order,
                &target_order,
                !timed_out,
                &active.barrier,
            ),
        };
        if tab_edge_changed {
            debug!("relayout placed directly because the tab bar changed edges");
            self.settle_window_relayout();
        } else if should_begin_relayout(workspace_animation, interactive_resize)
            && active.layout_reposition
                != super::relayout::LayoutRepositionPolicy::DirectManipulation
        {
            let (changed, uncovered): (Vec<_>, Vec<_>) = candidates
                .into_iter()
                .filter(|candidate| {
                    participates_in_relayout(&source_order, candidate.id)
                        || candidate.tab_visibility.is_some()
                })
                .filter(|candidate| candidate.changes_geometry())
                .partition(|candidate| {
                    !unfenced_off_output.contains(&candidate.id)
                        || super::audit::covers(
                            candidate.target_content.size,
                            self.views
                                .iter()
                                .find(|view| view.id() == candidate.id)
                                .and_then(super::View::committed_size),
                        )
                });
            if !uncovered.is_empty() {
                debug!(
                    members = ?uncovered.iter().map(|candidate| candidate.id).collect::<Vec<_>>(),
                    "relayout placed members directly: unfenced, off their output, and their content does not cover their target"
                );
            }
            let topology = if let Some(retained) = workspace_cover {
                ReadyRelayoutTopology::Stable {
                    retained,
                    opening: opening_topology,
                }
            } else if active.topology_changed
                && !opening_topology
                && !removal_topology_covered
                && !occluded_membership_change(&self.desktop, &source_order, &target_order)
            {
                ReadyRelayoutTopology::Unsafe
            } else {
                ReadyRelayoutTopology::Stable {
                    retained: occluded_retention(
                        &self.desktop,
                        &source_order,
                        &target_order,
                        |id| {
                            (!active.hidden_departures.contains(&id))
                                .then(|| self.retainable_presentation(id))
                                .flatten()
                        },
                    ),
                    opening: opening_topology,
                }
            };
            // The batch's source frame is drawn after the handoff, so a hidden
            // departure must already be out of that order.
            let source_order = without_departed(source_order, &active.hidden_departures);
            self.begin_ready_relayout(
                without_departed(source_order, &detached_closing),
                without_departed(target_order, &detached_closing),
                changed,
                topology,
                !timed_out,
                active.layout_reposition,
            );
        } else {
            debug!(
                workspace_animation,
                interactive_resize, "relayout skipped because another owner holds the round"
            );
            self.settle_window_relayout();
        }
        self.reconfigure_popups_for_output();
        self.presentation.release_clients(active.blocked_clients);
        self.presentation.timer_update = ResizeTransactionTimerUpdate::Cancel;

        if self.presentation.queued {
            self.resume_queued_resize_transaction();
        } else {
            self.finish_resize_transactions();
            self.flush_deferred_x11_configures();
        }
    }

    fn log_resize_transaction_timeout(&self, active: &ProtocolTransition) {
        info!(
            generation = active.generation,
            waiting = active.waiting_len(),
            "resize transaction timed out"
        );
        for participant in &active.waiting {
            let view = self
                .views
                .iter()
                .find(|view| view.id() == participant.view_id);
            let target = active
                .targets
                .iter()
                .find(|(view_id, _)| *view_id == participant.view_id)
                .map(|(_, target)| target);
            let evidence = view.and_then(|view| view.pending_commit_evidence());
            let next_commit_ready = evidence.is_some_and(|evidence| participant.is_ready(evidence));
            debug!(
                generation = active.generation,
                view = ?participant.view_id,
                protocol = view.map(|view| view.kind().label()).unwrap_or("missing"),
                required = ?participant.fence,
                next_commit_evidence = ?evidence,
                next_commit_ready,
                committed_size = ?view.and_then(|view| view.committed_size()),
                target_outer = ?target.map(|target| target.outer),
                target_content = ?target.map(|target| target.content),
                target_output = ?target.map(|target| target.output_name.as_str()),
                presented = ?self
                    .presentation
                    .presented
                    .view(participant.view_id)
                    .map(scene::PresentedView::target),
                presented_output = ?self
                    .presentation
                    .presented
                    .view(participant.view_id)
                    .map(scene::PresentedView::output_name),
                logical_output = ?self.desktop.output_name_for_view(participant.view_id),
                "resize transaction participant remained unready"
            );
        }
    }

    fn clear_presented_targets(&mut self) {
        // a minimized view keeps its geometry as a later restore source; see
        // `PresentedScene::release_held`
        let minimized = self
            .views
            .iter()
            .map(|view| view.id())
            .filter(|id| self.desktop.is_minimized(*id))
            .collect::<Vec<_>>();
        self.presentation
            .presented
            .release_held(|view_id| minimized.contains(&view_id));
    }
}

pub(super) fn rebind_barrier(barrier: &mut Option<Barrier>, from: &Barrier, to: &Barrier) -> bool {
    if barrier.as_ref() != Some(from) {
        return false;
    }
    *barrier = Some(to.clone());
    true
}

fn select_presented_target(
    move_overlay: Option<(LayoutRect, LayoutRect)>,
    held: Option<(LayoutRect, LayoutRect)>,
    logical: Option<(LayoutRect, LayoutRect)>,
) -> Option<(LayoutRect, LayoutRect)> {
    move_overlay.or(held).or(logical)
}

fn move_overlay_order(
    order: impl Iterator<Item = ViewId>,
    overlay: Option<ViewId>,
) -> impl Iterator<Item = ViewId> {
    overlay
        .into_iter()
        .chain(order.filter(move |id| Some(*id) != overlay))
}

fn same_presentation_membership(source: &[ViewId], target: &[ViewId]) -> bool {
    source.len() == target.len()
        && source.iter().all(|id| target.contains(id))
        && target.iter().all(|id| source.contains(id))
}

fn tab_bar_changed_edge(
    source: Option<&crate::desktop::TabBar>,
    target: Option<&crate::desktop::TabBar>,
) -> bool {
    source
        .zip(target)
        .is_some_and(|(source, target)| source.reservation.position != target.reservation.position)
}

fn presentation_membership_changed(presented: Option<&[ViewId]>, ready: &[ViewId]) -> bool {
    presented.is_some_and(|presented| !same_presentation_membership(presented, ready))
}

fn occluded_membership_change(
    desktop: &crate::desktop::DesktopState,
    source: &[ViewId],
    target: &[ViewId],
) -> bool {
    let mut entering_or_leaving = source
        .iter()
        .filter(|id| !target.contains(id))
        .chain(target.iter().filter(|id| !source.contains(id)))
        .copied()
        .peekable();
    entering_or_leaving.peek().is_some()
        && entering_or_leaving.all(|id| desktop.is_mapped_on_visible_workspace(id))
}

fn occluded_retention(
    desktop: &crate::desktop::DesktopState,
    source: &[ViewId],
    target: &[ViewId],
    presented: impl Fn(ViewId) -> Option<(LayoutRect, LayoutRect)>,
) -> Vec<RetainedBackground> {
    source
        .iter()
        .copied()
        .filter(|id| !target.contains(id) && desktop.is_mapped_on_visible_workspace(*id))
        .filter_map(|view_id| {
            let (outer, content) = presented(view_id)?;
            Some(RetainedBackground {
                view_id,
                outer,
                content,
            })
        })
        .collect()
}

fn covered_topology_removal(source: &[ViewId], target: &[ViewId], detached: &[ViewId]) -> bool {
    if same_presentation_membership(source, target) || target.iter().any(|id| !source.contains(id))
    {
        return false;
    }
    let removed = source
        .iter()
        .copied()
        .filter(|id| !target.contains(id))
        .collect::<Vec<_>>();
    !removed.is_empty() && removed.iter().all(|id| detached.contains(id))
}

/// drops windows whose close a round handed off
fn without_departed(mut order: Vec<ViewId>, departed: &[ViewId]) -> Vec<ViewId> {
    order.retain(|id| !departed.contains(id));
    order
}

fn covered_detached_topology_removal(
    source: &[ViewId],
    target: &[ViewId],
    departures: [&[ViewId]; 3],
) -> bool {
    let ready_target = target
        .iter()
        .copied()
        .filter(|id| !departures.iter().any(|views| views.contains(id)))
        .collect::<Vec<_>>();
    let detached = departures
        .into_iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    covered_topology_removal(source, &ready_target, &detached)
}

fn recomposing_views(source: &[PresentedCover], target: &[PresentedCover]) -> Vec<ViewId> {
    let fullscreen =
        |covers: &[PresentedCover]| PresentedCover::views_of(covers, CoverKind::Fullscreen);
    let (entered, left) = (fullscreen(target), fullscreen(source));
    entered
        .iter()
        .copied()
        .filter(|view| !left.contains(view))
        .chain(left.iter().copied().filter(|view| !entered.contains(view)))
        .collect()
}

fn workspace_cover_views(covers: &[PresentedCover]) -> Vec<ViewId> {
    PresentedCover::views_of(covers, CoverKind::Maximized)
        .into_iter()
        .chain(PresentedCover::views_of(covers, CoverKind::Layout))
        .collect()
}

fn workspace_cover_retention(
    source: &[ViewId],
    target: &[ViewId],
    source_cover: &[ViewId],
    target_cover: &[ViewId],
    same_workspace: impl Fn(ViewId, ViewId) -> bool,
    eligible: impl Fn(ViewId) -> bool,
    presented: impl Fn(ViewId) -> Option<(LayoutRect, LayoutRect)>,
) -> Option<Vec<RetainedBackground>> {
    let entered = target_cover
        .iter()
        .copied()
        .filter(|id| !source_cover.contains(id))
        .collect::<Vec<_>>();
    let exited = source_cover
        .iter()
        .copied()
        .filter(|id| !target_cover.contains(id))
        .collect::<Vec<_>>();
    let (view_id, entering) = match (entered.as_slice(), exited.as_slice()) {
        ([view_id], []) => (*view_id, true),
        ([], [view_id]) => (*view_id, false),
        _ => return None,
    };
    if !source.contains(&view_id) || !target.contains(&view_id) {
        return None;
    }
    let removed = source
        .iter()
        .copied()
        .filter(|id| !target.contains(id))
        .collect::<Vec<_>>();
    let added = target
        .iter()
        .copied()
        .filter(|id| !source.contains(id))
        .collect::<Vec<_>>();
    let changed = if entering {
        if !added.is_empty() || removed.is_empty() {
            return None;
        }
        &removed
    } else {
        if !removed.is_empty() || added.is_empty() {
            return None;
        }
        &added
    };
    (eligible(view_id)
        && changed
            .iter()
            .all(|id| eligible(*id) && same_workspace(view_id, *id)))
    .then(|| {
        if entering {
            removed
                .iter()
                .filter_map(|id| {
                    let (outer, content) = presented(*id)?;
                    Some(RetainedBackground {
                        view_id: *id,
                        outer,
                        content,
                    })
                })
                .collect()
        } else {
            Vec::new()
        }
    })
}

fn should_skip_superseded_completion(queued: bool, direct_manipulation: bool, ready: bool) -> bool {
    queued && !direct_manipulation && !ready
}

fn interactive_resize_completion(grab_active: bool, pending_chain: bool) -> bool {
    grab_active || pending_chain
}

fn direct_manipulation_completion(interactive_resize: bool, move_overlay: bool) -> bool {
    interactive_resize || move_overlay
}

fn should_begin_relayout(workspace_animation: bool, interactive_resize: bool) -> bool {
    !workspace_animation && !interactive_resize
}

fn participates_in_relayout(source_order: &[ViewId], candidate: ViewId) -> bool {
    source_order.contains(&candidate)
}

fn held_transaction_chain_is_idle(queued: bool, direct_manipulation_active: bool) -> bool {
    !queued && !direct_manipulation_active
}

/// size the next configure would carry for one participant. X11 roots are
/// configured with a rectangle covering both the held and target geometry, so
/// they cannot be compared against the target content size directly
fn protocol_target_size(
    is_x11: bool,
    presented_content: LayoutRect,
    target: LayoutRect,
) -> (i32, i32) {
    if is_x11 {
        x11_covering_target(presented_content, target).size
    } else {
        target.size
    }
}

fn x11_covering_target(held: LayoutRect, target: LayoutRect) -> LayoutRect {
    LayoutRect::new(
        target.location,
        (
            held.size.0.max(target.size.0),
            held.size.1.max(target.size.1),
        ),
    )
}

pub(crate) fn has_pending_buffer_removal(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        matches!(
            attributes.pending().buffer.as_ref(),
            Some(BufferAssignment::Removed)
        )
    })
}

#[cfg(test)]
mod tests {
    use smithay::wayland::compositor::Barrier;

    use super::scene;
    use super::{
        CoverKind, OutputDescriptor, PresentedCover, PresentedTarget, ProtocolTransition,
        RetainedBackground, SpecialPresentation, Transition, covered_detached_topology_removal,
        covered_topology_removal, direct_manipulation_completion, held_transaction_chain_is_idle,
        interactive_resize_completion, move_overlay_order, participates_in_relayout,
        presentation_membership_changed, rebind_barrier, same_presentation_membership,
        select_presented_target, should_begin_relayout, should_skip_superseded_completion,
        workspace_cover_retention, x11_covering_target,
    };
    use crate::desktop::{DesktopState, ViewId};
    use crate::layout::LayoutRect;
    use crate::shell::{LayoutRepositionPolicy, ShellState};

    #[test]
    fn a_returning_member_keeps_its_groups_source_across_an_interrupted_relayout() {
        use crate::desktop::{
            OutputDescriptor, OutputIdentity, TabDrop, TabDropSide, TiledMoveAnchor,
        };
        let mut shell = ShellState::default();
        let bounds = LayoutRect::new((0, 0), (1280, 720));
        shell.desktop.sync_outputs(vec![OutputDescriptor::new(
            OutputIdentity::new("only", "", "", ""),
            "only".to_owned(),
            bounds,
        )]);
        let returning = shell.desktop.create_view(false).expect("workspace");
        assert!(shell.desktop.map_view(returning));
        assert!(shell.desktop.group_toggle());
        let mut carrier = returning;
        for _ in 0..2 {
            carrier = shell.desktop.create_view(false).expect("workspace");
            let group = shell
                .desktop
                .resolve_opening_group(carrier, Default::default());
            shell.desktop.stage_opening_group(carrier, group);
            assert!(shell.desktop.map_view(carrier));
        }
        assert!(shell.desktop.leave_group_member(returning));
        let source_bar = shell.desktop.tab_bar(carrier).expect("incumbent");
        let grab = shell
            .desktop
            .begin_tiled_move(returning, TiledMoveAnchor::Preserve)
            .expect("move");
        shell.desktop.mark_move_overlay_moved(returning);
        shell.desktop.finish_tiled_move(
            &grab,
            (800.0, 12.0),
            Some(TabDrop {
                member: carrier,
                side: TabDropSide::Before,
            }),
        );
        let target_bar = shell.desktop.tab_bar(returning).expect("joined");
        let appearance = crate::shell::appearance::PresentedAppearance::new(
            Default::default(),
            Default::default(),
            0,
            Default::default(),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        shell.presentation.presented.set_view(
            carrier,
            (bounds, bounds),
            "only".to_owned(),
            false,
            appearance,
            Some(source_bar),
        );
        let source = shell
            .tab_motion_source(returning, &target_bar, &[returning, carrier])
            .expect("source group");
        assert_eq!(source.carrier, carrier);
        assert!(
            shell
                .tab_motion_source(returning, &target_bar, &[returning])
                .is_none()
        );
        shell.install_relayout_batch_for_test(vec![returning]);
        shell
            .visual_batch_mut()
            .expect("batch")
            .tab_sources
            .push(source);
        shell.presentation.presented.set_view(
            carrier,
            (bounds, bounds),
            "only".to_owned(),
            false,
            appearance,
            None,
        );
        shell.presentation.presented.set_view(
            returning,
            (bounds, bounds),
            "only".to_owned(),
            false,
            appearance,
            Some(target_bar.clone()),
        );
        assert_eq!(
            shell.tab_motion_source(returning, &target_bar, &[returning]),
            Some(source)
        );
        let mut foreign = target_bar.clone();
        assert!(shell.desktop.group_toggle());
        assert!(shell.desktop.group_toggle());
        foreign.group = shell.desktop.tab_bar(returning).expect("new group").group;
        assert_ne!(foreign.group, target_bar.group);
        assert!(shell.tab_motion_source(returning, &foreign, &[]).is_none());
        let _grab = shell
            .desktop
            .begin_tiled_move(returning, TiledMoveAnchor::Preserve)
            .expect("body grab");
        assert!(
            shell
                .tab_motion_source(returning, &target_bar, &[])
                .is_none()
        );
    }

    #[test]
    fn move_overlay_owns_tab_chrome_without_rewriting_held_membership() {
        for detach in [false, true] {
            let mut shell = ShellState::default();
            let bounds = LayoutRect::new((0, 0), (1280, 720));
            shell
                .desktop
                .sync_outputs(vec![crate::desktop::OutputDescriptor::new(
                    crate::desktop::OutputIdentity::new("only", "", "", ""),
                    "only".to_owned(),
                    bounds,
                )]);
            let first = shell.desktop.create_view(false).expect("workspace");
            assert!(shell.desktop.map_view(first));
            assert!(shell.desktop.group_toggle());
            let mut dragged = first;
            for _ in 0..3 {
                dragged = shell.desktop.create_view(false).expect("workspace");
                let target = shell
                    .desktop
                    .resolve_opening_group(dragged, Default::default());
                assert!(target.is_some());
                shell.desktop.stage_opening_group(dragged, target);
                assert!(shell.desktop.map_view(dragged));
            }
            let bar = shell.desktop.tab_bar(dragged).expect("four tabs");
            assert_eq!(bar.members.len(), 4);
            shell.presentation.presented.set_view(
                dragged,
                (bounds, bounds),
                "only".to_owned(),
                false,
                crate::shell::appearance::PresentedAppearance::new(
                    Default::default(),
                    Default::default(),
                    0,
                    Default::default(),
                    sweets_config::ViewOpacity::OPAQUE,
                    sweets_config::ViewDim::NONE,
                    None,
                ),
                Some(bar.clone()),
            );
            if detach {
                assert!(shell.desktop.leave_group_member(dragged));
            }
            assert_eq!(shell.presented_tab_bar(dragged), Some(bar.clone()));
            let _grab = shell
                .desktop
                .begin_tiled_move(dragged, crate::desktop::TiledMoveAnchor::Preserve)
                .expect("move");
            assert_eq!(
                shell.presented_tab_bar(dragged),
                (!detach).then_some(bar.clone())
            );
            assert_eq!(
                shell
                    .presentation
                    .presented
                    .view(dragged)
                    .and_then(scene::PresentedView::tabs),
                Some(&bar)
            );
        }
    }

    #[test]
    fn opening_acceptance_leaves_queued_work_for_geometry_materialization() {
        let mut shell = ShellState::default();
        shell.presentation.queue_latest();

        assert!(!shell.accept_window_open_frame("left"));
        assert!(shell.resize_transaction_is_queued());
        assert!(shell.materialize_window_resize_frame("left"));
        assert!(!shell.resize_transaction_is_queued());
    }

    #[test]
    fn unchanged_layout_keeps_a_queued_output_moves_authority() {
        let mut shell = crate::shell::ShellState::default();
        shell
            .desktop
            .sync_outputs(vec![crate::desktop::OutputDescriptor::new(
                crate::desktop::OutputIdentity::new("left", "", "", ""),
                "left".to_owned(),
                LayoutRect::new((0, 0), (1280, 720)),
            )]);
        assert!(
            shell
                .desktop
                .set_layout(sweets_config::LayoutKind::Scrolling)
        );
        shell.presentation.queue_latest();
        let view = crate::desktop::ViewId::for_test(1);
        shell
            .presentation
            .record_keyboard_output_move(view, "right", "left");

        assert!(!shell.set_layout(sweets_config::LayoutKind::Scrolling));
        let movement = shell.presentation.pending_keyboard_output_moves.get(&view);
        assert_eq!(
            movement.map(|movement| movement.source.as_str()),
            Some("right")
        );
        assert!(shell.presentation.queued);
    }

    #[test]
    fn queued_keyboard_moves_coalesce_per_view() {
        let mut presentation = super::Presentation::default();
        let first = crate::desktop::ViewId::for_test(1);
        let second = crate::desktop::ViewId::for_test(2);
        presentation.record_keyboard_output_move(first, "left", "middle");
        presentation.record_keyboard_output_move(second, "middle", "left");
        presentation.record_keyboard_output_move(first, "middle", "right");

        let moves = &presentation.pending_keyboard_output_moves;
        assert_eq!(
            moves
                .get(&first)
                .map(|movement| (movement.source.as_str(), movement.destination.as_str())),
            Some(("left", "right"))
        );
        assert_eq!(
            moves
                .get(&second)
                .map(|movement| (movement.source.as_str(), movement.destination.as_str())),
            Some(("middle", "left"))
        );

        presentation.record_keyboard_output_move(first, "right", "left");
        presentation.record_keyboard_output_move(second, "left", "left");
        assert!(
            !presentation
                .pending_keyboard_output_moves
                .contains_key(&first)
        );
        assert!(
            presentation
                .pending_keyboard_output_moves
                .contains_key(&second)
        );
    }
    #[test]
    fn held_special_overlay_remains_display_only_after_logical_hide() {
        let mut shell = ShellState::default();
        shell.presentation.presented.hold(
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
            Some(SpecialPresentation {
                output_name: "held".to_owned(),
                bounds: LayoutRect::new((10, 20), (800, 600)),
            }),
            None,
        );
        assert_eq!(
            shell.presented_special_output(),
            Some(("held", LayoutRect::new((10, 20), (800, 600))))
        );
        assert!(!shell.special_workspace_presented_at((10.0, 20.0).into()));
        assert!(!shell.special_workspace_presented_at((809.9, 619.9).into()));
        assert!(!shell.special_workspace_presented_at((810.0, 620.0).into()));
        assert!(!shell.special_workspace_presented_at((900.0, 100.0).into()));

        // a held sample with no overlay: the special workspace was hidden
        // while the sample still describes the visible desktop
        shell
            .presentation
            .presented
            .hold(Vec::new(), None, Vec::new(), Vec::new(), None, None);
        assert_eq!(shell.presented_special_output(), None);
        assert!(!shell.special_workspace_presented_at((100.0, 100.0).into()));
    }

    #[test]
    fn active_move_is_above_windows_from_earlier_output_groups() {
        let mut desktop = DesktopState::default();
        let Some(destination) = desktop.create_view(false) else {
            return;
        };
        let Some(source_sibling) = desktop.create_view(false) else {
            return;
        };
        let Some(dragged) = desktop.create_view(false) else {
            return;
        };
        let grouped_order = [destination, source_sibling, dragged];

        assert_eq!(
            move_overlay_order(grouped_order.into_iter(), Some(dragged)).collect::<Vec<_>>(),
            vec![dragged, destination, source_sibling]
        );
    }

    #[test]
    fn active_move_geometry_is_not_masked_by_a_held_transaction() {
        let moving = (
            LayoutRect::new((340, 180), (420, 260)),
            LayoutRect::new((344, 184), (412, 252)),
        );
        let held = (
            LayoutRect::new((500, 300), (420, 260)),
            LayoutRect::new((504, 304), (412, 252)),
        );
        let logical = (
            LayoutRect::new((0, 0), (420, 260)),
            LayoutRect::new((4, 4), (412, 252)),
        );

        assert_eq!(
            select_presented_target(Some(moving), Some(held), Some(logical)),
            Some(moving)
        );
        assert_eq!(
            select_presented_target(None, Some(held), Some(logical)),
            Some(held)
        );
    }

    #[test]
    fn topology_change_is_not_an_isolated_window_resize() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::new(
            crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        let Some(first) = desktop.create_view(false) else {
            return;
        };
        let Some(second) = desktop.create_view(false) else {
            return;
        };

        assert!(same_presentation_membership(
            &[first, second],
            &[second, first]
        ));
        assert!(!same_presentation_membership(&[first], &[first, second]));
        assert!(!same_presentation_membership(&[first, second], &[first]));

        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));
        let presented = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(desktop.begin_close_reflow(second));
        let retained_render_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(same_presentation_membership(
            &presented,
            &retained_render_order
        ));
        let ready_membership = retained_render_order
            .into_iter()
            .filter(|id| !desktop.is_closing(*id))
            .collect::<Vec<_>>();
        assert!(!same_presentation_membership(&presented, &ready_membership));
    }

    #[test]
    fn only_snapshot_covered_removals_admit_topology_relayout() {
        let first = ViewId::for_test(1);
        let second = ViewId::for_test(2);
        let third = ViewId::for_test(3);
        let newcomer = ViewId::for_test(4);

        assert!(covered_topology_removal(
            &[first, second, third],
            &[first, third],
            &[second],
        ));
        assert!(covered_topology_removal(
            &[first, second, third],
            &[first],
            &[second, third],
        ));
        assert!(!covered_topology_removal(
            &[first, second, third],
            &[first, third],
            &[],
        ));
        assert!(!covered_topology_removal(
            &[first, second, third],
            &[first, third, newcomer],
            &[second],
        ));
        assert!(!covered_topology_removal(
            &[first, second, third],
            &[third, second, first],
            &[],
        ));

        assert!(covered_detached_topology_removal(
            &[first, second, third],
            &[first, third],
            [&[], &[second], &[]],
        ));
        assert!(covered_detached_topology_removal(
            &[first, second, third],
            &[first, third],
            [&[second], &[], &[]],
        ));
        assert!(!covered_detached_topology_removal(
            &[first, second, third],
            &[first, third],
            [&[], &[], &[]],
        ));
    }

    #[test]
    fn only_a_fullscreen_state_change_recomposes_a_client() {
        let entering = ViewId::for_test(1);
        let leaving = ViewId::for_test(2);
        let staying = ViewId::for_test(3);
        let maximizing = ViewId::for_test(4);
        let cover = |view, kind| PresentedCover { view, kind };
        let source = [
            cover(leaving, CoverKind::Fullscreen),
            cover(staying, CoverKind::Fullscreen),
        ];
        let target = [
            cover(entering, CoverKind::Fullscreen),
            cover(staying, CoverKind::Fullscreen),
            cover(maximizing, CoverKind::Maximized),
        ];
        let recomposing = super::recomposing_views(&source, &target);
        assert!(recomposing.contains(&entering));
        assert!(recomposing.contains(&leaving));
        assert!(!recomposing.contains(&staying));
        assert!(!recomposing.contains(&maximizing));
        assert_eq!(recomposing.len(), 2);
        // a maximized window going fullscreen recomposes in both directions,
        // even though it covered its workspace the whole time
        let maximized = [cover(entering, CoverKind::Maximized)];
        let fullscreen = [cover(entering, CoverKind::Fullscreen)];
        assert_eq!(
            super::recomposing_views(&maximized, &fullscreen),
            vec![entering]
        );
        assert_eq!(
            super::recomposing_views(&fullscreen, &maximized),
            vec![entering]
        );
        assert!(super::recomposing_views(&maximized, &maximized).is_empty());
    }

    /// every view has the same rectangle here; the classification under test
    /// is about membership, and the geometry only has to be answerable
    fn test_rect() -> LayoutRect {
        LayoutRect::new((0, 0), (100, 100))
    }

    fn test_presented(_: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        Some((test_rect(), test_rect()))
    }

    #[test]
    fn workspace_cover_classification_is_exact_and_directional() {
        let cover = ViewId::for_test(1);
        let sibling = ViewId::for_test(2);
        let other_output = ViewId::for_test(3);
        let same_workspace = |first: ViewId, second: ViewId| {
            ((first == cover || first == sibling) && (second == cover || second == sibling))
                || (first == other_output && second == other_output)
        };

        let entering = workspace_cover_retention(
            &[cover, sibling, other_output],
            &[cover, other_output],
            &[],
            &[cover],
            same_workspace,
            |_| true,
            test_presented,
        )
        .expect("covered maximize entry");
        assert_eq!(
            entering,
            [RetainedBackground {
                view_id: sibling,
                outer: test_rect(),
                content: test_rect(),
            }]
        );

        let exiting = workspace_cover_retention(
            &[cover, other_output],
            &[cover, sibling, other_output],
            &[cover],
            &[],
            same_workspace,
            |_| true,
            test_presented,
        )
        .expect("prepared maximize exit");
        // directional: what an exiting cover uncovers is entering the
        // presentation, so there is nothing to retain underneath it
        assert!(exiting.is_empty());

        assert!(
            workspace_cover_retention(
                &[cover, sibling],
                &[cover, other_output],
                &[],
                &[cover],
                same_workspace,
                |_| true,
                test_presented,
            )
            .is_none()
        );
        assert!(
            workspace_cover_retention(
                &[cover, sibling],
                &[cover],
                &[],
                &[],
                same_workspace,
                |_| true,
                test_presented,
            )
            .is_none()
        );
        assert!(
            workspace_cover_retention(
                &[cover, sibling],
                &[cover],
                &[],
                &[cover],
                same_workspace,
                |id| id != sibling,
                test_presented,
            )
            .is_none()
        );
    }

    #[test]
    fn tiled_maximize_membership_forms_a_reversible_cover_transition() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::new(
            crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (1200, 800)),
        )]);
        let first = desktop.create_view(false).expect("first view");
        let maximized = desktop.create_view(false).expect("maximized view");
        let third = desktop.create_view(false).expect("third view");
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(maximized));
        assert!(desktop.map_view(third));
        assert!(desktop.focus(maximized));

        let tiled_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(desktop.set_maximized(maximized, true));
        let cover_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let entering = workspace_cover_retention(
            &tiled_order,
            &cover_order,
            &[],
            &[maximized],
            |left, right| desktop.workspace_for_view(left) == desktop.workspace_for_view(right),
            |id| desktop.is_mapped(id) && !desktop.is_closing(id),
            test_presented,
        )
        .expect("maximize entry");
        assert_eq!(entering.len(), 2);

        assert!(desktop.set_maximized(maximized, false));
        let restored_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let exiting = workspace_cover_retention(
            &cover_order,
            &restored_order,
            &[maximized],
            &[],
            |left, right| desktop.workspace_for_view(left) == desktop.workspace_for_view(right),
            |id| desktop.is_mapped(id) && !desktop.is_closing(id),
            test_presented,
        )
        .expect("maximize exit");
        assert!(exiting.is_empty());
    }

    #[test]
    fn occlusion_is_retained_and_departure_is_not() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::new(
            crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (1200, 800)),
        )]);
        let first = desktop.create_view(false).expect("first view");
        let second = desktop.create_view(false).expect("second view");
        let top = desktop.create_view(false).expect("third view");
        for id in [first, second, top] {
            assert!(desktop.map_view(id));
        }
        // mapping last leaves `top` focused, which is the tiled view monocle
        // then presents alone
        let tiled = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(desktop.set_layout(sweets_config::LayoutKind::Monocle));
        let occluded = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert_eq!(occluded, [top]);

        let retained = super::occluded_retention(&desktop, &tiled, &occluded, test_presented);
        let mut retained_ids = retained
            .iter()
            .map(|retained| retained.view_id)
            .collect::<Vec<_>>();
        retained_ids.sort_by_key(|id| id.number());
        assert_eq!(retained_ids, [first, second]);

        // minimizing is one of the ways a view leaves the desktop rather than
        // being covered, and it owns a transition of its own
        assert!(desktop.set_minimized(second, true));
        let retained = super::occluded_retention(&desktop, &tiled, &occluded, test_presented);
        assert_eq!(
            retained.iter().map(|r| r.view_id).collect::<Vec<_>>(),
            [first]
        );

        // a rectangle that cannot be answered is left out rather than guessed
        // at, exactly as the cover path leaves it out
        assert!(super::occluded_retention(&desktop, &tiled, &occluded, |_| None).is_empty());
    }

    #[test]
    fn forgetting_detached_close_member_recomputes_survivor_membership() {
        let first = ViewId::for_test(1);
        let closing = ViewId::for_test(2);
        let newcomer = ViewId::for_test(3);

        assert!(presentation_membership_changed(
            Some(&[first, closing]),
            &[first],
        ));
        assert!(!presentation_membership_changed(Some(&[first]), &[first],));
        assert!(presentation_membership_changed(
            Some(&[first]),
            &[first, newcomer],
        ));
    }

    #[test]
    fn an_empty_geometry_handoff_retires_the_superseded_relayout() {
        let mut shell = ShellState::default();
        shell.install_relayout_batch_for_test(vec![ViewId::for_test(1)]);
        let barrier = shell.presentation.queue_latest_with_blocker(None);

        shell.begin_resize_transaction();

        assert!(barrier.is_signaled());
        assert!(!shell.presentation.queued);
        assert!(
            shell.visual_batch().is_none(),
            "an outgoing image must not expose the previous relayout after it retires"
        );
    }

    #[test]
    fn forgetting_the_last_destroyed_motion_member_retires_its_batch() {
        let mut shell = ShellState::default();
        let destroyed = ViewId::for_test(1);
        shell.install_relayout_batch_for_test(vec![destroyed]);
        assert!(shell.visual_batch().is_some());

        shell.forget_resize_view(destroyed);

        assert!(shell.visual_batch().is_none());
    }

    #[test]
    fn x11_mixed_axis_resize_covers_held_and_target_presentations() {
        let held = LayoutRect::new((100, 50), (800, 700));
        let target = LayoutRect::new((200, 80), (1_000, 500));

        assert_eq!(
            x11_covering_target(held, target),
            LayoutRect::new((200, 80), (1_000, 700))
        );
        assert_eq!(
            x11_covering_target(target, held),
            LayoutRect::new((100, 50), (1_000, 700))
        );
    }

    fn protocol_round() -> ProtocolTransition {
        ProtocolTransition {
            generation: 1,
            barrier: Barrier::new(false),
            topology_changed: false,
            hidden_departures: Vec::new(),
            targets: Vec::new(),
            target: scene::TargetMembership::default(),
            waiting: Vec::new(),
            applying: Vec::new(),
            unfenced: Vec::new(),
            staged: false,
            blocked_clients: Default::default(),
            layout_reposition: LayoutRepositionPolicy::Disabled,
            keyboard_output_moves: Default::default(),
        }
    }

    #[test]
    fn popup_reconfiguration_waits_for_an_active_transaction() {
        let mut shell = ShellState::default();
        assert!(shell.reconfigure_popups_if_transaction_idle());

        shell.presentation.active = Some(Transition::Protocol(protocol_round()));

        assert!(!shell.reconfigure_popups_if_transaction_idle());
    }

    #[test]
    fn an_output_position_change_moves_the_held_view_and_its_round_together() {
        let output = |name, x| OutputDescriptor::test(name, LayoutRect::new((x, 0), (800, 600)));
        let mut shell = ShellState::default();
        shell.sync_output_topology(vec![output("A", 0), output("B", 800)]);
        let view = ViewId::for_test(1);
        let held = LayoutRect::new((800, 0), (400, 600));
        shell.presentation.presented.set_view(
            view,
            (held, held),
            "B".to_owned(),
            false,
            crate::shell::appearance::PresentedAppearance::new(
                Default::default(),
                Default::default(),
                0,
                Default::default(),
                sweets_config::ViewOpacity::OPAQUE,
                sweets_config::ViewDim::NONE,
                None,
            ),
            None,
        );
        let target = LayoutRect::new((1_200, 0), (400, 600));
        let mut round = protocol_round();
        round.targets = vec![(
            view,
            PresentedTarget {
                outer: target,
                content: target,
                output_name: "B".to_owned(),
                confined: false,
                maximized_to_edges: false,
                tabs: None,
            },
        )];
        round.target.special_overlay = Some(SpecialPresentation {
            output_name: "B".to_owned(),
            bounds: LayoutRect::new((800, 0), (800, 600)),
        });
        shell.presentation.active = Some(Transition::Protocol(round));

        // the monitor at the left goes away, so B takes its origin
        shell.sync_output_topology(vec![output("B", 0)]);

        let moved = LayoutRect::new((0, 0), (400, 600));
        assert_eq!(shell.presented_view_target(view), Some((moved, moved)));
        let round = shell
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .expect("round");
        let moved = LayoutRect::new((400, 0), (400, 600));
        assert_eq!(
            (round.targets[0].1.outer, round.targets[0].1.content),
            (moved, moved)
        );
        let overlay = round.target.special_overlay.as_ref().expect("overlay");
        assert_eq!(overlay.bounds, LayoutRect::new((0, 0), (800, 600)));
    }

    #[test]
    fn superseded_owner_rebinds_directly_to_the_latest_barrier() {
        let first = Barrier::new(false);
        let latest = Barrier::new(false);
        let unrelated = Barrier::new(false);
        let mut owner = Some(first.clone());

        assert!(!rebind_barrier(&mut owner, &unrelated, &latest));
        assert_eq!(owner.as_ref(), Some(&first));
        assert!(rebind_barrier(&mut owner, &first, &latest));
        assert_eq!(owner.as_ref(), Some(&latest));

        first.signal();
        assert!(first.is_signaled());
        assert!(!latest.is_signaled());
    }

    #[test]
    fn direct_manipulation_publishes_queued_intermediate_targets() {
        assert!(should_skip_superseded_completion(true, false, false));
        assert!(!should_skip_superseded_completion(true, true, false));
        assert!(!should_skip_superseded_completion(false, true, false));
    }

    #[test]
    fn a_ready_superseded_round_still_reaches_its_handoff() {
        assert!(!should_skip_superseded_completion(true, false, true));
        assert!(should_skip_superseded_completion(true, false, false));
    }

    #[test]
    fn pointer_release_keeps_the_final_completion_direct() {
        assert!(interactive_resize_completion(true, false));
        assert!(interactive_resize_completion(false, true));
        assert!(!interactive_resize_completion(false, false));
        assert!(!held_transaction_chain_is_idle(true, false));
        assert!(held_transaction_chain_is_idle(false, false));
    }

    #[test]
    fn tiled_move_keeps_sibling_relayout_eligible() {
        assert!(direct_manipulation_completion(false, true));
        assert!(should_begin_relayout(false, false));
        assert!(!should_begin_relayout(false, true));
    }

    #[test]
    fn coalesced_opening_relayout_contains_only_previously_displayed_windows() {
        let mut desktop = DesktopState::default();
        let existing = desktop.create_view(false).expect("existing view");
        let newcomer = desktop.create_view(false).expect("new view");
        let source_order = [existing];

        assert!(participates_in_relayout(&source_order, existing));
        assert!(!participates_in_relayout(&source_order, newcomer));
    }
}

#[cfg(test)]
mod overview_tests {
    #[test]
    fn held_round_and_capture_keep_the_accepted_camera_while_display_prepares() {
        use crate::{
            desktop::{OutputDescriptor, OutputIdentity},
            layout::LayoutRect,
            shell::ShellState,
        };
        use std::{path::Path, time::Duration};
        let config = sweets_config::load_source(
            Path::new("/test/held-camera.lua"),
            b"sweets.animations({enabled=true,overview={duration=100}})",
        )
        .expect("config");
        let mut shell = ShellState::new(&config);
        shell.sync_output_topology(vec![OutputDescriptor::new(
            OutputIdentity::new("A", "", "", ""),
            "A".to_owned(),
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        shell.set_overview_output_scales(vec![("A".to_owned(), 1.0)]);
        shell.set_overview_open(!shell.overview_open(), None);
        shell.prepare_overview_frame("A", Duration::ZERO);
        shell.accept_overview_frame("A");
        let accepted = shell.presented_overview().expect("accepted source");
        shell.prepare_overview_frame("A", Duration::from_millis(50));
        assert_ne!(
            shell.overview_scene(crate::capture::ScenePurpose::Display),
            Some(accepted.clone())
        );
        assert_eq!(
            shell.overview_scene(crate::capture::ScenePurpose::Capture(
                sweets_config::CaptureKind::OneShot
            )),
            Some(accepted.clone())
        );
        shell.presentation.queued = true;
        assert_eq!(
            shell.overview_scene(crate::capture::ScenePurpose::Display),
            Some(accepted)
        );
        assert!(!shell.accept_overview_frame("A"));
        assert!(!shell.prepare_overview_frame("A", Duration::from_millis(80)));
    }
    #[test]
    fn output_sync_settles_camera_before_capturing_the_topology_round() {
        use crate::{
            desktop::{OutputDescriptor, OutputIdentity},
            layout::LayoutRect,
            shell::ShellState,
        };
        let config = sweets_config::load_source(
            std::path::Path::new("/test/output-camera.lua"),
            b"sweets.animations({enabled=true})",
        )
        .expect("config");
        let mut shell = ShellState::new(&config);
        let output = |width| {
            OutputDescriptor::new(
                OutputIdentity::new("A", "", "", ""),
                "A".to_owned(),
                LayoutRect::new((0, 0), (width, 600)),
            )
        };
        shell.sync_output_topology(vec![output(800)]);
        shell.set_overview_output_scales(vec![("A".to_owned(), 1.0)]);
        shell.set_overview_open(!shell.overview_open(), None);
        assert!(shell.presentation.overview.is_some());
        shell.begin_output_sync();
        assert!(shell.presentation.overview.is_none());
        assert!(shell.presentation.presented.overview().is_some());
        shell.sync_output_topology(vec![output(1000)]);
        assert!(
            shell.presentation.presented.overview().is_some(),
            "settlement discarded the new topology round's source"
        );
    }
}
