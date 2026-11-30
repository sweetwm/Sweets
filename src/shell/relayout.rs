use std::time::Duration;

use crate::{desktop::ViewId, layout::LayoutRect};
use tracing::debug;

use super::{
    ShellState,
    transition::{
        motion::{GeometryMotion, MotionAccept, MotionClock, MotionOutputs, MotionSample},
        movement::{MoveGeometry, WindowMovement},
        resize::{ResizeEnd, ResizeGeometry, ResizeVisual, WindowResize},
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RelayoutPrimitive {
    Move,
    Resize,
}

/// one admitted member and how it travels
struct RelayoutMember {
    candidate: ReadyRelayoutCandidate,
    primitive: RelayoutPrimitive,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum LayoutRepositionPolicy {
    #[default]
    Disabled,
    DirectManipulation,
    Fallback,
    TabbedColumn {
        view_id: ViewId,
    },
    ForceMouseDrop {
        view_id: ViewId,
        source_location: (i32, i32),
        cross_output: bool,
    },
    KeyboardOutputMove {
        members: Vec<ViewId>,
        source_output: String,
    },
}

impl LayoutRepositionPolicy {
    fn forced_source_location(&self, view_id: ViewId) -> Option<(i32, i32)> {
        match self {
            Self::ForceMouseDrop {
                view_id: owner,
                source_location,
                ..
            } if *owner == view_id => Some(*source_location),
            Self::Disabled
            | Self::DirectManipulation
            | Self::Fallback
            | Self::TabbedColumn { .. }
            | Self::ForceMouseDrop { .. }
            | Self::KeyboardOutputMove { .. } => None,
        }
    }

    /// the logical output this keyboard move is reversing or departing from
    pub(in crate::shell) fn keyboard_source_output(&self, view_id: ViewId) -> Option<&str> {
        match self {
            Self::KeyboardOutputMove {
                members,
                source_output,
            } if members.contains(&view_id) => Some(source_output),
            Self::Disabled
            | Self::DirectManipulation
            | Self::Fallback
            | Self::TabbedColumn { .. }
            | Self::ForceMouseDrop { .. }
            | Self::KeyboardOutputMove { .. } => None,
        }
    }

    /// true for members a keyboard output move carries across the seam
    fn migrates_across_outputs(&self, view_id: ViewId) -> bool {
        self.keyboard_source_output(view_id).is_some()
    }

    fn permits_output_transfer(&self, view_id: ViewId, source: &str, target: Option<&str>) -> bool {
        self.migrates_across_outputs(view_id) && target.is_some_and(|target| target != source)
    }

    /// the window a pointer release dropped, if this policy carries one
    pub(in crate::shell) fn dropped_view(&self) -> Option<ViewId> {
        match self {
            Self::ForceMouseDrop { view_id, .. } => Some(*view_id),
            Self::Disabled
            | Self::DirectManipulation
            | Self::Fallback
            | Self::TabbedColumn { .. }
            | Self::KeyboardOutputMove { .. } => None,
        }
    }

    /// true while this member's motion may only be drawn on its own output
    fn motion_is_output_exclusive(&self, view_id: ViewId) -> bool {
        !self.migrates_across_outputs(view_id)
            && !matches!(
                self,
                Self::ForceMouseDrop {
                    view_id: owner,
                    cross_output: true,
                    ..
                } if *owner == view_id
            )
    }
}

pub(super) fn keyboard_output_reposition(
    view_id: Option<ViewId>,
    source_output: Option<&str>,
    target_output: Option<&str>,
) -> LayoutRepositionPolicy {
    match (view_id, source_output, target_output) {
        (Some(view_id), Some(source), Some(target)) if source != target => {
            LayoutRepositionPolicy::KeyboardOutputMove {
                members: vec![view_id],
                source_output: source.to_owned(),
            }
        }
        _ => LayoutRepositionPolicy::Disabled,
    }
}

#[derive(Clone)]
pub(super) struct ReadyRelayoutCandidate {
    pub(super) id: ViewId,
    pub(super) source_outer: LayoutRect,
    pub(super) source_content: LayoutRect,
    pub(super) source_output: String,
    pub(super) source_visual: ResizeVisual,
    pub(super) target_outer: LayoutRect,
    pub(super) target_content: LayoutRect,
    pub(super) target_visual: ResizeVisual,
    /// set when this candidate took over a window that was still opening
    pub(super) residual: Option<super::transition::resize::ResizeResidual>,
    pub(super) recomposes: bool,
    pub(super) outgoing_tabs: Option<crate::desktop::TabBar>,
    pub(super) tab_source: Option<super::tabs::TabMotionSource>,
    pub(super) tab_visibility: Option<super::transition::visibility::VisibilityDirection>,
}

impl ReadyRelayoutCandidate {
    /// true when this candidate's slot actually moves or changes size, which
    /// is what makes it a relayout member and what supersedes any opening the
    /// view still owns
    pub(super) fn changes_geometry(&self) -> bool {
        self.source_outer != self.target_outer
            || self.source_content != self.target_content
            || self.tab_visibility.is_some()
    }
}

pub(super) struct RelayoutBatch {
    source_order: Vec<ViewId>,
    target_order: Vec<ViewId>,
    members: Vec<ViewId>,
    retained_background: Vec<RetainedBackground>,
    pub(super) tab_sources: Vec<super::tabs::TabMotionSource>,
    clock: Option<MotionClock>,
    pending: Option<PendingRelayoutFrame>,
}

/// One shared sample, accepted once by its clock and independently by each
/// participant's pacing output. Deferred participants can replace an unrendered
/// sample without holding back outputs that are ready for another frame.
struct PendingRelayoutFrame {
    sample: MotionSample,
    accepted: Option<MotionAccept>,
}

impl RelayoutBatch {
    fn prepare_frame(&mut self, sampled_at: Duration) -> Option<MotionSample> {
        let sample = self.clock.as_mut()?.begin_sample(sampled_at)?;
        self.pending = Some(PendingRelayoutFrame {
            sample,
            accepted: None,
        });
        Some(sample)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RetainedBackground {
    pub(super) view_id: ViewId,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
}

pub(super) enum ReadyRelayoutTopology {
    Stable(Vec<RetainedBackground>),
    Unsafe,
}

impl ShellState {
    pub(crate) fn prepare_window_relayout_frame(
        &mut self,
        sampled_at: Duration,
        ready_outputs: &[String],
    ) -> bool {
        let eligible = |motion: &GeometryMotion| {
            motion.is_coordinated_relayout()
                && ready_outputs
                    .iter()
                    .any(|name| name == motion.pacing_output())
        };
        let expected = self
            .views
            .iter()
            .filter_map(|view| view.motion.as_ref())
            .filter(|motion| eligible(motion))
            .count();
        if expected == 0 {
            return false;
        }
        let Some(sample) = self
            .visual_batch_mut()
            .and_then(|batch| batch.prepare_frame(sampled_at))
        else {
            return false;
        };
        // Readiness selects a subset to sample, but the complete participant
        // roster must still agree with the batch that owns their clock.
        let expected_members = self.visual_batch().map_or(0, |batch| batch.members.len());
        let live_members = self
            .views
            .iter()
            .filter_map(|view| view.motion.as_ref())
            .filter(|motion| motion.is_coordinated_relayout())
            .count();
        let prepared: usize = self
            .views
            .iter_mut()
            .filter_map(|view| view.motion.as_mut())
            .filter(|motion| eligible(motion))
            .map(|motion| usize::from(motion.prepare_shared(sample)))
            .sum();
        if prepared != expected || prepared == 0 || live_members != expected_members {
            debug!(
                prepared,
                expected,
                expected_members,
                live_members,
                "relayout settled because its clock and participant set diverged"
            );
            self.settle_window_relayout();
            return false;
        }
        true
    }

    /// Accept only participants whose pacing output submitted this sample.
    /// Native outputs can defer independently while a page flip is pending.
    pub(crate) fn accept_window_relayout_frame(&mut self, output_name: &str) -> bool {
        let has_pending = self
            .views
            .iter()
            .filter_map(|view| view.motion.as_ref())
            .any(|motion| {
                motion.is_coordinated_relayout()
                    && motion.has_pending_sample()
                    && motion.pacing_output() == output_name
            });
        if !has_pending {
            return false;
        }
        let accepted = {
            let Some(batch) = self.visual_batch_mut() else {
                return false;
            };
            let (Some(clock), Some(pending)) = (&mut batch.clock, &mut batch.pending) else {
                return false;
            };
            *pending
                .accepted
                .get_or_insert_with(|| clock.accept(pending.sample))
        };
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let motion = view.motion.as_mut().filter(|motion| {
                    motion.is_coordinated_relayout()
                        && motion.has_pending_sample()
                        && motion.pacing_output() == output_name
                })?;
                motion.accept_shared(accepted).then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in completed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.motion = None;
            }
        }
        self.prune_relayout_batch();
        true
    }

    pub(in crate::shell) fn hold_window_relayout_clock(&mut self) -> bool {
        let Some(batch) = self.visual_batch_mut() else {
            return false;
        };
        batch.pending = None;
        batch.clock.as_mut().is_some_and(MotionClock::hold)
    }

    pub(in crate::shell) fn resume_window_relayout_clock(&mut self) -> bool {
        self.visual_batch_mut()
            .and_then(|batch| batch.clock.as_mut())
            .is_some_and(MotionClock::resume)
    }

    pub(in crate::shell) fn window_relayout_clock_is_held(&self) -> bool {
        self.visual_batch()
            .and_then(|batch| batch.clock.as_ref())
            .is_some_and(MotionClock::is_held)
    }

    fn occluded_member_is_drawable(&self, view_id: ViewId, target: (i32, i32)) -> bool {
        self.desktop.is_occluded_by_layout(view_id)
            && super::audit::covers(
                target,
                self.views
                    .iter()
                    .find(|view| view.id() == view_id)
                    .and_then(super::View::committed_size),
            )
    }

    fn retain_occluded_background_only(
        &mut self,
        source_order: Vec<ViewId>,
        target_order: Vec<ViewId>,
        retained_background: Vec<RetainedBackground>,
    ) -> bool {
        self.settle_window_relayout();
        if retained_background.is_empty()
            || !self.retention_opening_is_live(&source_order, &target_order)
        {
            return false;
        }
        debug!(
            retained = ?retained_background.iter().map(|retained| retained.view_id).collect::<Vec<_>>(),
            "admitted a round that only retains the views it occluded"
        );
        self.install_visual_phase(RelayoutBatch {
            source_order,
            target_order,
            members: Vec::new(),
            retained_background,
            tab_sources: Vec::new(),
            clock: None,
            pending: None,
        });
        true
    }

    fn retention_opening_is_live(&self, source_order: &[ViewId], target_order: &[ViewId]) -> bool {
        target_order
            .iter()
            .filter(|id| !source_order.contains(id))
            .any(|id| {
                self.views
                    .iter()
                    .any(|view| view.id() == *id && view.open.is_some())
            })
    }

    pub(super) fn begin_ready_relayout(
        &mut self,
        source_order: Vec<ViewId>,
        target_order: Vec<ViewId>,
        candidates: Vec<ReadyRelayoutCandidate>,
        topology: ReadyRelayoutTopology,
        covering_ready: bool,
        layout_reposition: LayoutRepositionPolicy,
    ) -> bool {
        let (topology_changed, mut retained_background) = match topology {
            ReadyRelayoutTopology::Stable(retained) => (false, retained),
            ReadyRelayoutTopology::Unsafe => (true, Vec::new()),
        };
        let changed = candidates
            .into_iter()
            .filter_map(|mut candidate| {
                (candidate.source_outer, candidate.source_content) = forced_source_geometry(
                    &layout_reposition,
                    candidate.id,
                    candidate.source_outer,
                    candidate.source_content,
                );
                classify_geometry(
                    candidate.source_outer,
                    candidate.source_content,
                    candidate.target_outer,
                    candidate.target_content,
                )
                .or_else(|| candidate.tab_visibility.map(|_| RelayoutPrimitive::Resize))
                .map(|primitive| RelayoutMember {
                    primitive,
                    candidate,
                })
            })
            .collect::<Vec<_>>();
        let dragged = self.motion_owned_by_pointer_grab();
        let changed = changed
            .into_iter()
            .filter(|member| Some(member.candidate.id) != dragged)
            .collect::<Vec<_>>();
        let changed = changed
            .into_iter()
            .filter(|member| !member.candidate.recomposes)
            .collect::<Vec<_>>();
        if changed.is_empty() {
            debug!("relayout admission skipped because no displayed source geometry changed");
            return self.retain_occluded_background_only(
                source_order,
                target_order,
                retained_background,
            );
        }

        let ineligible = changed
            .iter()
            .filter_map(|member| {
                let candidate = &member.candidate;
                ineligible_member(
                    ResizeGeometry {
                        outer: candidate.source_outer,
                        content: candidate.source_content,
                    },
                    ResizeGeometry {
                        outer: candidate.target_outer,
                        content: candidate.target_content,
                    },
                    candidate_output_ownership_is_valid(
                        &layout_reposition,
                        candidate.id,
                        &candidate.source_output,
                        self.desktop.output_name_for_view(candidate.id),
                        self.continuing_crossing(candidate.id).is_some(),
                    ),
                    self.desktop.is_visible(candidate.id)
                        || self.tab_source_is_drawable(candidate)
                        || self.occluded_member_is_drawable(
                            candidate.id,
                            candidate.target_content.size,
                        ),
                )
                .map(|reason| {
                    (
                        candidate.id,
                        reason,
                        candidate.source_output.clone(),
                        self.desktop
                            .output_name_for_view(candidate.id)
                            .map(str::to_owned),
                        self.continuing_crossing(candidate.id).map(str::to_owned),
                        candidate.source_content,
                        candidate.target_content.size,
                        self.views
                            .iter()
                            .find(|view| view.id() == candidate.id)
                            .and_then(super::View::committed_size),
                        self.resize_accepted_target(candidate.id),
                        self.tab_source_is_drawable(candidate),
                    )
                })
            })
            .collect::<Vec<_>>();
        if !ineligible.is_empty() {
            debug!(
                detail = ?ineligible,
                policy = ?layout_reposition,
                "relayout admission placed ineligible members directly"
            );
        }
        let changed = changed
            .into_iter()
            .filter(|member| !ineligible.iter().any(|(id, ..)| *id == member.candidate.id))
            .collect::<Vec<_>>();
        if changed.is_empty() {
            debug!("relayout admission skipped because every member was ineligible");
            return self.retain_occluded_background_only(
                source_order,
                target_order,
                retained_background,
            );
        }

        // only a resize carries an interrupted opening's transform and fade,
        // so a round taking one over resizes even when no size changes
        let needs_resize = changed.iter().any(|member| {
            member.primitive == RelayoutPrimitive::Resize
                || member.candidate.residual.is_some()
                || member.candidate.tab_visibility.is_some()
        });
        let needs_move = changed
            .iter()
            .any(|member| member.primitive == RelayoutPrimitive::Move);
        // one family paces every geometry motion, so a round's members share
        // this clock whether they travel, resize, or do both
        let spec = self.animations.window_move();
        let overview_relayout = source_order.len() == target_order.len()
            && source_order.iter().all(|id| target_order.contains(id))
            && self.overview_open()
            && self.overview_presented()
            && self.presentation.overview.is_none()
            && self.presentation.pending_overview.is_none()
            && self.animations.enabled()
            && changed.iter().all(|member| {
                self.desktop.output_name_for_view(member.candidate.id)
                    == Some(member.candidate.source_output.as_str())
            });
        if !((overview_relayout || self.window_animations_enabled())
            && covering_ready
            && !topology_changed
            && spec.enabled()
            && !spec.duration().is_zero())
        {
            debug!(
                members = changed.len(),
                topology_changed,
                covering_ready,
                needs_move,
                needs_resize,
                animations_enabled = self.window_animations_enabled(),
                move_enabled = spec.enabled(),
                move_duration_ms = spec.duration().milliseconds(),
                ?layout_reposition,
                candidates = ?changed
                    .iter()
                    .map(|member| (
                        member.candidate.id,
                        member.candidate.source_content.size,
                        member.candidate.target_content.size,
                        member.primitive,
                    ))
                    .collect::<Vec<_>>(),
                "relayout admission selected the immediate fallback"
            );
            self.settle_window_relayout();
            return false;
        }

        let generation = self.next_generation();
        let expected_members = changed.len();
        let crossing = changed
            .iter()
            .map(|member| member.candidate.id)
            .filter(|id| self.continuing_crossing(*id).is_some())
            .collect::<Vec<_>>();
        for view in &mut self.views {
            if Some(view.id()) != dragged {
                view.motion = None;
            }
        }
        let tab_sources = changed
            .iter()
            .filter_map(|member| member.candidate.tab_source)
            .collect();
        let mut members = Vec::with_capacity(changed.len());
        for RelayoutMember {
            candidate,
            primitive,
        } in changed
        {
            let outputs = if layout_reposition.motion_is_output_exclusive(candidate.id)
                && !crossing.contains(&candidate.id)
            {
                MotionOutputs::Confined
            } else {
                MotionOutputs::Crossing(
                    self.desktop
                        .output_name_for_view(candidate.id)
                        .unwrap_or(candidate.source_output.as_str())
                        .to_owned(),
                )
            };
            let Some(view) = self.views.iter_mut().find(|view| view.id() == candidate.id) else {
                continue;
            };
            view.open = None;
            if needs_resize {
                view.motion = Some(GeometryMotion::Resize(
                    WindowResize::participant(
                        generation,
                        candidate.source_output,
                        ResizeEnd {
                            geometry: ResizeGeometry {
                                outer: candidate.source_outer,
                                content: candidate.source_content,
                            },
                            visual: candidate.source_visual,
                        },
                        ResizeEnd {
                            geometry: ResizeGeometry {
                                outer: candidate.target_outer,
                                content: candidate.target_content,
                            },
                            visual: candidate.target_visual,
                        },
                        candidate.residual,
                    )
                    .with_outputs(outputs)
                    .with_outgoing_tabs(candidate.outgoing_tabs)
                    .with_tab_visibility(candidate.tab_visibility),
                ));
            } else if primitive == RelayoutPrimitive::Move {
                view.motion = Some(GeometryMotion::Move(
                    WindowMovement::participant(
                        generation,
                        candidate.source_output,
                        MoveGeometry {
                            outer: candidate.source_outer,
                            content: candidate.source_content,
                        },
                        MoveGeometry {
                            outer: candidate.target_outer,
                            content: candidate.target_content,
                        },
                    )
                    .with_outputs(outputs),
                ));
            }
            members.push(candidate.id);
        }
        let installed = self
            .views
            .iter()
            .filter(|view| Some(view.id()) != dragged && view.motion.is_some())
            .count();
        if members.len() != expected_members || members.len() != installed || members.is_empty() {
            debug!(
                members = members.len(),
                expected_members,
                installed,
                ?layout_reposition,
                "relayout admission dropped an incomplete batch"
            );
            self.settle_window_relayout();
            return false;
        }
        retained_background.retain(|retained| !members.contains(&retained.view_id));
        let batch = RelayoutBatch {
            source_order,
            target_order,
            members,
            retained_background,
            tab_sources,
            clock: Some(MotionClock::new(generation, spec)),
            pending: None,
        };
        debug!(
            members = batch.members.len(),
            needs_move,
            needs_resize,
            overview_move = overview_relayout && !needs_resize,
            overview_resize = overview_relayout && needs_resize,
            ?layout_reposition,
            ?batch.members,
            "admitted coordinated relayout"
        );
        self.install_visual_phase(batch);
        true
    }

    /// settles every geometry motion this cosmetic round owns, which is every
    /// view except the one [`ShellState::motion_owned_by_pointer_grab`] names
    pub(crate) fn settle_window_relayout(&mut self) -> bool {
        let dragged = self.motion_owned_by_pointer_grab();
        let changed = self
            .views
            .iter()
            .any(|view| Some(view.id()) != dragged && view.motion.is_some());
        for view in &mut self.views {
            if Some(view.id()) != dragged {
                view.motion = None;
            }
        }
        self.clear_visual_phase();
        changed
    }

    /// true while this view may only be drawn on the output it is presented on
    pub(super) fn view_presentation_is_output_confined(&self, view_id: ViewId) -> bool {
        self.views
            .iter()
            .find(|view| view.id() == view_id)
            .is_some_and(|view| {
                effective_output_exclusive(
                    view.motion.as_ref().map(GeometryMotion::exclusive_output),
                    self.presented_view_output_exclusive(view_id),
                    self.desktop.presentation_is_output_confined(view_id),
                )
            })
    }

    pub(super) fn relayout_presentation_order(&self) -> Option<Vec<ViewId>> {
        let batch = self.visual_batch()?;
        if batch.members.is_empty() {
            // a round that only retains still owns the order, because what it
            // retains is exactly what the target order does not name
            if batch.retained_background.is_empty() {
                return None;
            }
            return Some(compose_relayout_order(
                &batch.source_order,
                &batch.target_order,
                &[],
                &[],
                &[],
                &batch
                    .retained_background
                    .iter()
                    .map(|retained| retained.view_id)
                    .collect::<Vec<_>>(),
                false,
            ));
        }
        let source_pending = batch
            .clock
            .as_ref()
            .is_some_and(MotionClock::is_source_phase);
        if source_pending {
            return Some(compose_relayout_order(
                &batch.source_order,
                &batch.target_order,
                &batch.members,
                &[],
                &[],
                &[],
                true,
            ));
        }
        let overlay = batch
            .source_order
            .iter()
            .copied()
            .filter(|id| {
                self.views
                    .iter()
                    .find(|view| view.id() == *id)
                    .is_some_and(|view| match view.motion.as_ref() {
                        Some(GeometryMotion::Move(movement)) => !movement.scene_is_endpoint(),
                        Some(GeometryMotion::Resize(resize)) => !resize.scene_is_endpoint(),
                        None => false,
                    })
            })
            .collect::<Vec<_>>();
        let seam = overlay
            .iter()
            .copied()
            .filter(|id| !self.view_presentation_is_output_confined(*id))
            .collect::<Vec<_>>();
        let retained = batch
            .retained_background
            .iter()
            .map(|retained| retained.view_id)
            .collect::<Vec<_>>();
        let mut order = compose_relayout_order(
            &batch.source_order,
            &batch.target_order,
            &batch.members,
            &overlay,
            &seam,
            &retained,
            false,
        );
        self.order_column_tab_fades(&mut order, &batch.source_order, &batch.members);
        Some(order)
    }

    pub(super) fn retained_background_geometry(
        &self,
        view_id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect)> {
        self.visual_batch()?
            .retained_background
            .iter()
            .find(|retained| retained.view_id == view_id)
            .map(|retained| (retained.outer, retained.content))
    }

    pub(super) fn retained_background_input_order(&self) -> Option<Vec<ViewId>> {
        let batch = self.visual_batch()?;
        let draws_below = !batch.retained_background.is_empty()
            || batch
                .members
                .iter()
                .any(|id| !batch.target_order.contains(id));
        draws_below.then(|| batch.target_order.clone())
    }

    pub(super) fn prune_relayout_batch(&mut self) {
        let animating = self
            .views
            .iter()
            .filter(|view| view.motion.is_some())
            .map(super::View::id)
            .collect::<Vec<_>>();
        let opening = self
            .views
            .iter()
            .filter(|view| view.open.is_some())
            .map(super::View::id)
            .collect::<Vec<_>>();
        let pending = self
            .views
            .iter()
            .filter_map(|view| view.motion.as_ref())
            .any(|motion| motion.is_coordinated_relayout() && motion.has_pending_sample());
        let Some(batch) = self.visual_batch_mut() else {
            return;
        };
        batch.members.retain(|id| animating.contains(id));
        // Destruction can remove the last deferred participant too. Never
        // leave already accepted survivors waiting for its obsolete sample.
        if !pending {
            batch.pending = None;
        }
        // a round that only retains is paced by the opening that displaced
        // what it holds, so it retires with that opening rather than with a
        // motion it never had
        let retains = !batch.retained_background.is_empty()
            && batch
                .target_order
                .iter()
                .filter(|id| !batch.source_order.contains(id))
                .any(|id| opening.contains(id));
        if batch.members.is_empty() && !retains {
            self.clear_visual_phase();
        }
    }

    #[cfg(test)]
    pub(super) fn install_relayout_batch_for_test(&mut self, members: Vec<ViewId>) {
        let generation = self.next_generation();
        self.install_visual_phase(RelayoutBatch {
            source_order: members.clone(),
            target_order: members.clone(),
            members,
            retained_background: Vec::new(),
            tab_sources: Vec::new(),
            clock: Some(MotionClock::new(generation, self.animations.window_move())),
            pending: None,
        });
    }
}

fn forced_source_geometry(
    policy: &LayoutRepositionPolicy,
    view_id: ViewId,
    mut outer: LayoutRect,
    mut content: LayoutRect,
) -> (LayoutRect, LayoutRect) {
    let Some(source_location) = policy.forced_source_location(view_id) else {
        return (outer, content);
    };
    let offset = (
        source_location.0.saturating_sub(outer.location.0),
        source_location.1.saturating_sub(outer.location.1),
    );
    outer.location = source_location;
    content.location = (
        content.location.0.saturating_add(offset.0),
        content.location.1.saturating_add(offset.1),
    );
    (outer, content)
}

fn classify_geometry(
    source_outer: LayoutRect,
    source_content: LayoutRect,
    target_outer: LayoutRect,
    target_content: LayoutRect,
) -> Option<RelayoutPrimitive> {
    if source_outer == target_outer && source_content == target_content {
        return None;
    }
    let pure_translation = source_outer.size == target_outer.size
        && source_content.size == target_content.size
        && translation(source_outer, target_outer) == translation(source_content, target_content);
    Some(if pure_translation {
        RelayoutPrimitive::Move
    } else {
        RelayoutPrimitive::Resize
    })
}

fn positive(rect: LayoutRect) -> bool {
    rect.size.0 > 0 && rect.size.1 > 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MemberIneligibility {
    /// a rectangle with a non-positive extent cannot be interpolated
    DegenerateGeometry,
    /// this member changes output, and this round's policy does not carry it
    OutputTransfer,
    /// not drawn by this round, so it has nothing to animate
    NotVisible,
}

fn ineligible_member(
    source: ResizeGeometry,
    target: ResizeGeometry,
    ownership_is_valid: bool,
    drawn: bool,
) -> Option<MemberIneligibility> {
    if !drawn {
        return Some(MemberIneligibility::NotVisible);
    }
    if !positive(source.outer)
        || !positive(source.content)
        || !positive(target.outer)
        || !positive(target.content)
    {
        return Some(MemberIneligibility::DegenerateGeometry);
    }
    (!ownership_is_valid).then_some(MemberIneligibility::OutputTransfer)
}

fn candidate_output_ownership_is_valid(
    policy: &LayoutRepositionPolicy,
    view_id: ViewId,
    source: &str,
    target: Option<&str>,
    continues_crossing: bool,
) -> bool {
    target == Some(source)
        || policy.permits_output_transfer(view_id, source, target)
        || continues_crossing
}

fn translation(source: LayoutRect, target: LayoutRect) -> (i32, i32) {
    (
        target.location.0.saturating_sub(source.location.0),
        target.location.1.saturating_sub(source.location.1),
    )
}

fn compose_relayout_order(
    source: &[ViewId],
    target: &[ViewId],
    members: &[ViewId],
    overlay: &[ViewId],
    seam: &[ViewId],
    retained_background: &[ViewId],
    source_pending: bool,
) -> Vec<ViewId> {
    if source_pending {
        return source.to_vec();
    }
    let animating = |id: &ViewId| members.contains(id) || overlay.contains(id);
    let occluded = |id: &ViewId| members.contains(id) && !target.contains(id);
    let hoisted = overlay
        .iter()
        .copied()
        .filter(|id| (seam.contains(id) || !target.contains(id)) && !occluded(id))
        .collect::<Vec<_>>();
    let mut composed = hoisted.clone();
    let mut rest = target
        .iter()
        .copied()
        .filter(|id| !hoisted.contains(id))
        .peekable();
    while let Some(id) = rest.next() {
        if !animating(&id) {
            composed.push(id);
            continue;
        }
        // one run of animating views, reordered among themselves
        let mut run = vec![id];
        while rest.peek().is_some_and(animating) {
            run.extend(rest.next());
        }
        composed.extend(
            source
                .iter()
                .copied()
                .filter(|id| overlay.contains(id) && run.contains(id)),
        );
        composed.extend(run.into_iter().filter(|id| !overlay.contains(id)));
    }
    composed.extend(
        retained_background
            .iter()
            .copied()
            .filter(|id| !overlay.contains(id))
            .chain(members.iter().copied().filter(occluded))
            .filter(|id| !target.contains(id)),
    );
    composed
}

fn effective_output_exclusive(live: Option<bool>, retained: Option<bool>, settled: bool) -> bool {
    live.unwrap_or_else(|| retained.unwrap_or(settled))
}

#[cfg(test)]
mod tests {
    use super::{
        LayoutRepositionPolicy, MemberIneligibility, RelayoutPrimitive,
        candidate_output_ownership_is_valid, classify_geometry, compose_relayout_order,
        effective_output_exclusive, forced_source_geometry, ineligible_member,
        keyboard_output_reposition,
    };
    use crate::shell::transition::resize::ResizeGeometry;
    use crate::{desktop::DesktopState, layout::LayoutRect};

    #[test]
    fn an_ineligible_member_is_a_property_of_that_member_alone() {
        let rect = |width, height| ResizeGeometry {
            outer: LayoutRect::new((0, 0), (width, height)),
            content: LayoutRect::new((0, 0), (width, height)),
        };
        let (source, target) = (rect(100, 100), rect(200, 100));
        // the ordinary member of a reflow: visible, positive, staying put
        assert_eq!(ineligible_member(source, target, true, true), None);
        // not drawn, so it has nothing to animate and settles nobody else
        assert_eq!(
            ineligible_member(source, target, true, false),
            Some(MemberIneligibility::NotVisible)
        );
        assert_eq!(
            ineligible_member(source, target, false, true),
            Some(MemberIneligibility::OutputTransfer)
        );
        assert_eq!(
            ineligible_member(source, rect(100, 0), true, true),
            Some(MemberIneligibility::DegenerateGeometry)
        );
        // an undrawn window is reported as undrawn rather than as whichever
        // later check also failed, so the log names the cause a reader needs
        assert_eq!(
            ineligible_member(rect(0, 100), target, false, false),
            Some(MemberIneligibility::NotVisible)
        );
    }

    #[test]
    fn a_keyboard_output_move_carries_its_members_and_keeps_survivors_confined() {
        let moved = crate::desktop::ViewId::for_test(1);
        let other_moved = crate::desktop::ViewId::for_test(2);
        let survivor = crate::desktop::ViewId::for_test(3);
        let policy = LayoutRepositionPolicy::KeyboardOutputMove {
            members: vec![moved, other_moved],
            source_output: "DP-1".to_owned(),
        };
        assert!(policy.migrates_across_outputs(moved));
        assert!(policy.migrates_across_outputs(other_moved));
        assert!(!policy.migrates_across_outputs(survivor));
        assert!(!LayoutRepositionPolicy::Fallback.migrates_across_outputs(moved));
    }

    #[test]
    fn only_the_named_view_may_change_output_and_the_batch_may_touch_any() {
        let moved = crate::desktop::ViewId::for_test(1);
        let survivor = crate::desktop::ViewId::for_test(2);
        let mouse_drop = LayoutRepositionPolicy::ForceMouseDrop {
            view_id: moved,
            source_location: (1920, 120),
            cross_output: true,
        };
        let keyboard_move = LayoutRepositionPolicy::KeyboardOutputMove {
            members: vec![moved],
            source_output: "DP-4".to_owned(),
        };
        assert!(candidate_output_ownership_is_valid(
            &LayoutRepositionPolicy::Disabled,
            survivor,
            "DP-4",
            Some("DP-4"),
            false
        ));
        assert!(candidate_output_ownership_is_valid(
            &keyboard_move,
            moved,
            "DP-4",
            Some("DP-1"),
            false
        ));
        assert!(!candidate_output_ownership_is_valid(
            &keyboard_move,
            survivor,
            "DP-4",
            Some("DP-1"),
            false
        ));
        assert!(!candidate_output_ownership_is_valid(
            &keyboard_move,
            moved,
            "DP-4",
            None,
            false
        ));
        assert!(LayoutRepositionPolicy::Disabled.motion_is_output_exclusive(moved));
        assert!(LayoutRepositionPolicy::Fallback.motion_is_output_exclusive(moved));
        assert!(!mouse_drop.motion_is_output_exclusive(moved));
        assert!(mouse_drop.motion_is_output_exclusive(survivor));
        assert!(
            LayoutRepositionPolicy::ForceMouseDrop {
                view_id: moved,
                source_location: (640, 120),
                cross_output: false,
            }
            .motion_is_output_exclusive(moved)
        );
        assert!(!keyboard_move.motion_is_output_exclusive(moved));
        assert!(keyboard_move.motion_is_output_exclusive(survivor));
    }

    #[test]
    fn keyboard_output_move_names_its_source_output_only_when_it_changes() {
        let moved = crate::desktop::ViewId::for_test(1);

        assert_eq!(
            keyboard_output_reposition(Some(moved), Some("DP-4"), Some("DP-1")),
            LayoutRepositionPolicy::KeyboardOutputMove {
                members: vec![moved],
                source_output: "DP-4".to_owned(),
            }
        );
        assert_eq!(
            keyboard_output_reposition(Some(moved), Some("DP-4"), Some("DP-4")),
            LayoutRepositionPolicy::Disabled
        );
        assert_eq!(
            keyboard_output_reposition(Some(moved), Some("DP-4"), None),
            LayoutRepositionPolicy::Disabled
        );
    }

    #[test]
    fn keyboard_output_move_retains_the_logical_source_for_a_reversal() {
        let moved = crate::desktop::ViewId::for_test(1);
        let policy = keyboard_output_reposition(Some(moved), Some("DP-1"), Some("DP-2"));

        assert_eq!(policy.keyboard_source_output(moved), Some("DP-1"));
    }

    #[test]
    fn an_interrupted_crossing_is_admitted_and_resizes_out_of_its_own_image() {
        let crossing = crate::desktop::ViewId::for_test(1);
        let policy = LayoutRepositionPolicy::Disabled;

        assert!(candidate_output_ownership_is_valid(
            &policy,
            crossing,
            "DP-2",
            Some("DP-1"),
            true
        ));
        assert!(!candidate_output_ownership_is_valid(
            &policy,
            crossing,
            "DP-2",
            Some("DP-1"),
            false
        ));
    }

    #[test]
    fn live_crossing_overrides_retained_and_scrolling_output_confinement() {
        assert!(effective_output_exclusive(None, Some(true), false));
        assert!(effective_output_exclusive(Some(true), Some(false), false));
        assert!(!effective_output_exclusive(Some(false), Some(true), true));
        assert!(!effective_output_exclusive(None, Some(false), true));
        assert!(effective_output_exclusive(None, None, true));
        assert!(!effective_output_exclusive(None, None, false));
    }

    #[test]
    fn mouse_drop_release_location_replaces_a_stale_held_tile_source() {
        let view_id = crate::desktop::ViewId::for_test(1);
        let stale_outer = LayoutRect::new((20, 40), (500, 700));
        let stale_content = LayoutRect::new((24, 44), (492, 692));
        let released = (640, 180);
        let (outer, content) = forced_source_geometry(
            &LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released,
                cross_output: false,
            },
            view_id,
            stale_outer,
            stale_content,
        );

        assert_eq!(outer, LayoutRect::new(released, (500, 700)));
        assert_eq!(content, LayoutRect::new((644, 184), (492, 692)));
        assert_eq!(
            forced_source_geometry(
                &LayoutRepositionPolicy::Disabled,
                view_id,
                stale_outer,
                stale_content,
            ),
            (stale_outer, stale_content)
        );
    }

    #[test]
    fn equal_slot_reorder_uses_the_live_movement_primitive() {
        assert_eq!(
            classify_geometry(
                LayoutRect::new((100, 200), (400, 120)),
                LayoutRect::new((102, 202), (396, 116)),
                LayoutRect::new((100, 400), (400, 120)),
                LayoutRect::new((102, 402), (396, 116)),
            ),
            Some(RelayoutPrimitive::Move)
        );
    }

    #[test]
    fn one_pixel_stack_remainder_uses_the_snapshot_resize_primitive() {
        assert_eq!(
            classify_geometry(
                LayoutRect::new((100, 200), (400, 121)),
                LayoutRect::new((102, 202), (396, 117)),
                LayoutRect::new((100, 400), (400, 120)),
                LayoutRect::new((102, 402), (396, 116)),
            ),
            Some(RelayoutPrimitive::Resize)
        );
    }

    #[test]
    fn unchanged_member_does_not_join_the_batch() {
        let geometry = LayoutRect::new((100, 200), (400, 120));
        assert_eq!(
            classify_geometry(geometry, geometry, geometry, geometry),
            None
        );
    }

    #[test]
    fn batch_keeps_source_order_until_start_then_hands_off_once() {
        let mut desktop = DesktopState::default();
        let first = desktop.create_view(false).expect("first view");
        let second = desktop.create_view(false).expect("second view");
        let third = desktop.create_view(false).expect("third view");
        let source = [first, second, third];
        let target = [third, second, first];

        assert_eq!(
            compose_relayout_order(&source, &target, &source, &[], &[], &[], true),
            source
        );
        assert_eq!(
            compose_relayout_order(&source, &target, &source, &[first, third], &[], &[], false),
            [first, third, second]
        );
        assert_eq!(
            compose_relayout_order(&source, &target, &source, &[], &[], &[], false),
            target
        );
        assert_eq!(
            compose_relayout_order(
                &source,
                &[third],
                &[third],
                &[third],
                &[],
                &[first, second],
                false
            ),
            [third, first, second]
        );
    }

    #[test]
    fn the_hoist_does_not_cross_a_view_the_round_is_not_moving() {
        let mut desktop = DesktopState::default();
        let floating = desktop.create_view(false).expect("floating view");
        let first = desktop.create_view(false).expect("first view");
        let second = desktop.create_view(false).expect("second view");
        // the desktop stacks a floating window above every tiled one.
        let target = [floating, first, second];
        let source = [floating, second, first];
        let members = [first, second];

        assert_eq!(
            compose_relayout_order(&source, &target, &members, &members, &[], &[], false),
            [floating, second, first]
        );
    }

    #[test]
    fn a_member_the_round_occluded_is_drawn_below_the_views_that_remain() {
        let mut desktop = DesktopState::default();
        let arriving = desktop.create_view(false).expect("arriving view");
        let staying = desktop.create_view(false).expect("staying view");
        let occluded = desktop.create_view(false).expect("occluded view");
        let source = [arriving, occluded, staying];
        let target = [arriving, staying];
        let members = [arriving, occluded];

        assert_eq!(
            compose_relayout_order(&source, &target, &members, &members, &[], &[], false),
            [arriving, staying, occluded]
        );
    }

    #[test]
    fn a_traveller_crossing_a_seam_is_not_ranked_against_one_output() {
        let mut desktop = DesktopState::default();
        let crossing = desktop.create_view(false).expect("crossing view");
        let near = desktop.create_view(false).expect("near view");
        let far = desktop.create_view(false).expect("far view");
        let source = [crossing, near, far];
        let target = [near, far, crossing];
        let members = [crossing];

        assert_eq!(
            compose_relayout_order(&source, &target, &members, &members, &members, &[], false),
            [crossing, near, far]
        );
    }
}

#[cfg(test)]
#[path = "relayout/pacing_tests.rs"]
mod pacing_tests;
