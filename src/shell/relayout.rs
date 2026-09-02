use std::time::Duration;

use crate::{desktop::ViewId, layout::LayoutRect};
use tracing::debug;

use super::{
    ShellState,
    transition::{
        motion::{GeometryMotion, MotionOutputs},
        movement::{MoveGeometry, WindowMovement},
        resize::{ResizeEnd, ResizeGeometry, ResizeVisual, WindowResize},
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RelayoutPrimitive {
    Move,
    Resize,
}

/// One admitted member and how it travels.
struct RelayoutMember {
    candidate: ReadyRelayoutCandidate,
    primitive: RelayoutPrimitive,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum LayoutRepositionPolicy {
    #[default]
    Disabled,
    Fallback,
    ForceMouseDrop {
        view_id: ViewId,
        source_location: (i32, i32),
        cross_output: bool,
    },
    KeyboardOutputMove {
        view_id: ViewId,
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
            | Self::Fallback
            | Self::ForceMouseDrop { .. }
            | Self::KeyboardOutputMove { .. } => None,
        }
    }

    /// The logical output this keyboard move is reversing or departing from
    pub(in crate::shell) fn keyboard_source_output(&self, view_id: ViewId) -> Option<&str> {
        match self {
            Self::KeyboardOutputMove {
                view_id: owner,
                source_output,
            } if *owner == view_id => Some(source_output),
            Self::Disabled
            | Self::Fallback
            | Self::ForceMouseDrop { .. }
            | Self::KeyboardOutputMove { .. } => None,
        }
    }

    /// True while this member is the window a keyboard output move is
    /// carrying across the seam
    fn migrates_across_outputs(&self, view_id: ViewId) -> bool {
        matches!(self, Self::KeyboardOutputMove { view_id: owner, .. } if *owner == view_id)
    }

    fn permits_output_transfer(&self, view_id: ViewId, source: &str, target: Option<&str>) -> bool {
        self.migrates_across_outputs(view_id) && target.is_some_and(|target| target != source)
    }

    /// The window a pointer release dropped, if this policy carries one
    pub(in crate::shell) fn dropped_view(&self) -> Option<ViewId> {
        match self {
            Self::ForceMouseDrop { view_id, .. } => Some(*view_id),
            Self::Disabled | Self::Fallback | Self::KeyboardOutputMove { .. } => None,
        }
    }

    /// True while this member's motion may only be drawn on its own output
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
                view_id,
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
    /// Set when this candidate took over a window that was still opening
    pub(super) residual: Option<super::transition::resize::ResizeResidual>,
    pub(super) recomposes: bool,
}

impl ReadyRelayoutCandidate {
    /// True when this candidate's slot actually moves or changes size, which
    /// is what makes it a relayout member and what supersedes any opening the
    /// view still owns
    pub(super) fn changes_geometry(&self) -> bool {
        self.source_outer != self.target_outer || self.source_content != self.target_content
    }
}

#[derive(Default)]
pub(super) struct RelayoutBatch {
    source_order: Vec<ViewId>,
    target_order: Vec<ViewId>,
    members: Vec<ViewId>,
    retained_background: Vec<RetainedBackground>,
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
    pub(crate) fn prepare_window_relayout_frame(&mut self, sampled_at: Duration) -> bool {
        let mut prepared = false;
        for motion in self
            .views
            .iter_mut()
            .filter_map(|view| view.motion.as_mut())
            .filter(|motion| motion.is_coordinated_relayout())
        {
            prepared |= motion.prepare(sampled_at);
        }
        prepared
    }

    pub(crate) fn accept_window_relayout_frame(&mut self) -> bool {
        let expected = self.visual_batch().map_or(0, |batch| batch.members.len());
        if expected == 0 {
            return false;
        }
        let mut live = 0;
        let mut all_pending = true;
        for motion in self
            .views
            .iter()
            .filter_map(|view| view.motion.as_ref())
            .filter(|motion| motion.is_coordinated_relayout())
        {
            live += 1;
            all_pending &= motion.has_pending_sample();
        }
        if live != expected || !all_pending {
            return false;
        }

        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let motion = view
                    .motion
                    .as_mut()
                    .filter(|motion| motion.is_coordinated_relayout())?;
                motion.accept().then_some(view.id())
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
            self.settle_window_relayout();
            return false;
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
            self.settle_window_relayout();
            return false;
        }

        let needs_resize = changed
            .iter()
            .any(|member| member.primitive == RelayoutPrimitive::Resize);
        let needs_move = changed
            .iter()
            .any(|member| member.primitive == RelayoutPrimitive::Move);
        let move_spec = self.animations.window_move();
        let resize_spec = self.animations.window_resize();
        let common_ready = self.animations.enabled() && covering_ready && !topology_changed;
        let natural_available = common_ready
            && (!needs_move || move_spec.enabled() && !move_spec.duration().is_zero())
            && (!needs_resize || resize_spec.enabled() && !resize_spec.duration().is_zero());
        let position_only_available =
            common_ready && move_spec.enabled() && !move_spec.duration().is_zero();
        let Some(position_only) = select_relayout_admission(
            natural_available,
            position_only_available,
            &layout_reposition,
        ) else {
            debug!(
                members = changed.len(),
                topology_changed,
                covering_ready,
                needs_move,
                needs_resize,
                animations_enabled = self.animations.enabled(),
                move_enabled = move_spec.enabled(),
                move_duration_ms = move_spec.duration().milliseconds(),
                resize_enabled = resize_spec.enabled(),
                resize_duration_ms = resize_spec.duration().milliseconds(),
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
        };
        let natural_enabled = !position_only;

        let generation = self.next_generation();
        let spec = if natural_enabled && needs_resize {
            resize_spec
        } else {
            move_spec
        };
        let expected_members = changed
            .iter()
            .filter(|member| {
                !position_only || {
                    let (source, target) = reposition_geometry(
                        &layout_reposition,
                        member.candidate.source_outer,
                        member.candidate.target_outer,
                        member.candidate.target_content,
                    );
                    source != target
                }
            })
            .count();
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
        let mut members = Vec::with_capacity(changed.len());
        for RelayoutMember {
            candidate,
            primitive,
        } in changed
        {
            let position_geometry = position_only.then(|| {
                reposition_geometry(
                    &layout_reposition,
                    candidate.source_outer,
                    candidate.target_outer,
                    candidate.target_content,
                )
            });
            if position_geometry.is_some_and(|(source, target)| source == target) {
                continue;
            }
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
            if let Some((source, target)) = position_geometry {
                view.motion = Some(
                    GeometryMotion::Move(
                        WindowMovement::new(
                            generation,
                            candidate.source_output,
                            source,
                            target,
                            spec,
                        )
                        .with_outputs(outputs),
                    )
                    .coordinated_relayout(),
                );
            } else if needs_resize {
                view.motion = Some(
                    GeometryMotion::Resize(
                        WindowResize::new(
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
                            spec,
                        )
                        .with_outputs(outputs),
                    )
                    .coordinated_relayout(),
                );
            } else if primitive == RelayoutPrimitive::Move {
                view.motion = Some(
                    GeometryMotion::Move(
                        WindowMovement::new(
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
                            spec,
                        )
                        .with_outputs(outputs),
                    )
                    .coordinated_relayout(),
                );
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
        };
        debug!(
            members = batch.members.len(),
            needs_move,
            needs_resize,
            position_only,
            ?layout_reposition,
            ?batch.members,
            "admitted coordinated relayout"
        );
        self.install_visual_phase(batch);
        true
    }

    /// Settles every geometry motion this cosmetic round owns, which is every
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

    /// True while this view may only be drawn on the output it is presented on
    pub(super) fn motion_owns_output_presentation(&self, view_id: ViewId) -> bool {
        self.views
            .iter()
            .find(|view| view.id() == view_id)
            .is_some_and(|view| {
                live_or_retained_output_exclusive(
                    view.motion.as_ref().map(GeometryMotion::exclusive_output),
                    self.presented_view_output_exclusive(view_id),
                )
            })
    }

    pub(super) fn relayout_presentation_order(&self) -> Option<Vec<ViewId>> {
        let batch = self.visual_batch()?;
        if batch.members.is_empty() {
            return None;
        }
        let source_pending = batch.members.iter().any(|id| {
            self.views
                .iter()
                .find(|view| view.id() == *id)
                .is_some_and(|view| match view.motion.as_ref() {
                    Some(GeometryMotion::Move(movement)) => movement.is_source_phase(),
                    Some(GeometryMotion::Resize(resize)) => resize.is_source_phase(),
                    None => false,
                })
        });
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
            .filter(|id| !self.motion_owns_output_presentation(*id))
            .collect::<Vec<_>>();
        let retained = batch
            .retained_background
            .iter()
            .map(|retained| retained.view_id)
            .collect::<Vec<_>>();
        Some(compose_relayout_order(
            &batch.source_order,
            &batch.target_order,
            &batch.members,
            &overlay,
            &seam,
            &retained,
            false,
        ))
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
        let Some(batch) = self.visual_batch_mut() else {
            return;
        };
        batch.members.retain(|id| animating.contains(id));
        if batch.members.is_empty() {
            self.clear_visual_phase();
        }
    }
}

fn select_relayout_admission(
    natural_available: bool,
    position_only_available: bool,
    policy: &LayoutRepositionPolicy,
) -> Option<bool> {
    match policy {
        LayoutRepositionPolicy::Disabled => natural_available.then_some(false),
        LayoutRepositionPolicy::Fallback
        | LayoutRepositionPolicy::KeyboardOutputMove { .. }
        | LayoutRepositionPolicy::ForceMouseDrop { .. }
            if natural_available =>
        {
            Some(false)
        }
        LayoutRepositionPolicy::Fallback
        | LayoutRepositionPolicy::KeyboardOutputMove { .. }
        | LayoutRepositionPolicy::ForceMouseDrop { .. } => position_only_available.then_some(true),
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
    /// A rectangle with a non-positive extent cannot be interpolated
    DegenerateGeometry,
    /// This member changes output, and this round's policy does not carry it
    OutputTransfer,
    /// Not drawn by this round, so it has nothing to animate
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

fn reposition_geometry(
    policy: &LayoutRepositionPolicy,
    source_outer: LayoutRect,
    target_outer: LayoutRect,
    target_content: LayoutRect,
) -> (MoveGeometry, MoveGeometry) {
    let source_location = reposition_source_location(policy, source_outer, target_outer);
    let offset = (
        source_location.0.saturating_sub(target_outer.location.0),
        source_location.1.saturating_sub(target_outer.location.1),
    );
    let source = MoveGeometry {
        outer: LayoutRect::new(source_location, target_outer.size),
        content: LayoutRect::new(
            (
                target_content.location.0.saturating_add(offset.0),
                target_content.location.1.saturating_add(offset.1),
            ),
            target_content.size,
        ),
    };
    let target = MoveGeometry {
        outer: target_outer,
        content: target_content,
    };
    (source, target)
}

fn reposition_source_location(
    policy: &LayoutRepositionPolicy,
    source: LayoutRect,
    target: LayoutRect,
) -> (i32, i32) {
    if *policy != LayoutRepositionPolicy::Fallback
        || source.location != target.location
        || source.size == target.size
    {
        return source.location;
    }
    let centered_axis = |location: i32, source_size: i32, target_size: i32| {
        if target_size < source_size {
            location.saturating_add(source_size.saturating_sub(target_size) / 2)
        } else {
            location
        }
    };
    (
        centered_axis(source.location.0, source.size.0, target.size.0),
        centered_axis(source.location.1, source.size.1, target.size.1),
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
        // One run of animating views, reordered among themselves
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

fn live_or_retained_output_exclusive(live: Option<bool>, retained: bool) -> bool {
    live.unwrap_or(retained)
}

#[cfg(test)]
mod tests {
    use super::{
        LayoutRepositionPolicy, MemberIneligibility, RelayoutPrimitive,
        candidate_output_ownership_is_valid, classify_geometry, compose_relayout_order,
        forced_source_geometry, ineligible_member, keyboard_output_reposition,
        live_or_retained_output_exclusive, reposition_geometry, select_relayout_admission,
    };
    use crate::shell::transition::resize::{
        ResizeContentPath, ResizeGeometry, resize_content_path,
    };
    use crate::{desktop::DesktopState, layout::LayoutRect};

    #[test]
    fn an_ineligible_member_is_a_property_of_that_member_alone() {
        let rect = |width, height| ResizeGeometry {
            outer: LayoutRect::new((0, 0), (width, height)),
            content: LayoutRect::new((0, 0), (width, height)),
        };
        let (source, target) = (rect(100, 100), rect(200, 100));
        // The ordinary member of a reflow: visible, positive, staying put
        assert_eq!(ineligible_member(source, target, true, true), None);
        // Not drawn, so it has nothing to animate and settles nobody else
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
        // An undrawn window is reported as undrawn rather than as whichever
        // later check also failed, so the log names the cause a reader needs
        assert_eq!(
            ineligible_member(rect(0, 100), target, false, false),
            Some(MemberIneligibility::NotVisible)
        );
    }

    #[test]
    fn a_pointer_drop_is_admitted_as_an_ordinary_relayout_batch() {
        let dropped = crate::desktop::ViewId::for_test(1);
        let force = LayoutRepositionPolicy::ForceMouseDrop {
            view_id: dropped,
            source_location: (600, 160),
            cross_output: false,
        };
        assert_eq!(
            select_relayout_admission(true, true, &LayoutRepositionPolicy::Disabled),
            Some(false)
        );
        assert_eq!(
            select_relayout_admission(true, true, &LayoutRepositionPolicy::Fallback),
            Some(false)
        );
        // Natural is preferred, for the drop exactly as for its survivors
        assert_eq!(select_relayout_admission(true, true, &force), Some(false));
        assert_eq!(select_relayout_admission(true, false, &force), Some(false));
        assert_eq!(
            select_relayout_admission(false, true, &LayoutRepositionPolicy::Fallback),
            Some(true)
        );
        assert_eq!(select_relayout_admission(false, true, &force), Some(true));
        assert_eq!(select_relayout_admission(false, false, &force), None);
    }

    #[test]
    fn a_keyboard_output_move_carries_its_own_window_and_animates_survivors_naturally() {
        let moved = crate::desktop::ViewId::for_test(1);
        let survivor = crate::desktop::ViewId::for_test(2);
        let policy = LayoutRepositionPolicy::KeyboardOutputMove {
            view_id: moved,
            source_output: "DP-1".to_owned(),
        };
        assert!(policy.migrates_across_outputs(moved));
        assert!(!policy.migrates_across_outputs(survivor));
        assert!(!LayoutRepositionPolicy::Fallback.migrates_across_outputs(moved));
        assert_eq!(select_relayout_admission(true, true, &policy), Some(false));
        assert_eq!(select_relayout_admission(false, true, &policy), Some(true));
        assert_eq!(
            select_relayout_admission(
                true,
                true,
                &LayoutRepositionPolicy::ForceMouseDrop {
                    view_id: moved,
                    source_location: (1_920, 120),
                    cross_output: true,
                },
            ),
            Some(false)
        );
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
            view_id: moved,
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
    fn keyboard_output_move_uses_complete_final_size_at_the_held_source_origin() {
        let moved = crate::desktop::ViewId::for_test(1);
        let source = LayoutRect::new((100, 80), (620, 700));
        let target = LayoutRect::new((1928, 8), (1264, 884));
        let target_content = LayoutRect::new((1931, 11), (1258, 878));
        let (proxy, endpoint) = reposition_geometry(
            &LayoutRepositionPolicy::KeyboardOutputMove {
                view_id: moved,
                source_output: "DP-4".to_owned(),
            },
            source,
            target,
            target_content,
        );
        assert_eq!(proxy.outer, LayoutRect::new(source.location, target.size));
        assert_eq!(proxy.content.size, target_content.size);
        assert_eq!(proxy.content.location, (103, 83));
        assert_eq!(endpoint.outer, target);
        assert_eq!(endpoint.content, target_content);
        assert_eq!(
            keyboard_output_reposition(Some(moved), Some("DP-4"), Some("DP-1")),
            LayoutRepositionPolicy::KeyboardOutputMove {
                view_id: moved,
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
    fn interrupted_movement_retains_its_output_boundary_until_the_next_owner() {
        assert!(live_or_retained_output_exclusive(None, true));
        assert!(live_or_retained_output_exclusive(Some(true), false));
        assert!(!live_or_retained_output_exclusive(Some(false), true));
        assert!(!live_or_retained_output_exclusive(None, false));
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
    fn layout_reposition_uses_final_natural_size_at_the_old_slot_origin() {
        let old_outer = LayoutRect::new((100, 200), (300, 700));
        let old_content = LayoutRect::new((104, 204), (292, 692));
        let new_outer = LayoutRect::new((500, 40), (700, 300));
        let new_content = LayoutRect::new((504, 44), (692, 292));
        assert!(matches!(
            resize_content_path(
                ResizeGeometry {
                    outer: old_outer,
                    content: old_content,
                },
                ResizeGeometry {
                    outer: new_outer,
                    content: new_content,
                },
            ),
            ResizeContentPath::Mixed(_)
        ));
        let (source, target) = reposition_geometry(
            &LayoutRepositionPolicy::Fallback,
            old_outer,
            new_outer,
            new_content,
        );

        assert_eq!(source.outer, LayoutRect::new((100, 200), (700, 300)));
        assert_eq!(source.content, LayoutRect::new((104, 204), (692, 292)));
        assert_eq!(target.outer, LayoutRect::new((500, 40), (700, 300)));
        assert_eq!(target.content, LayoutRect::new((504, 44), (692, 292)));
        assert_eq!(source.outer.size, target.outer.size);
        assert_eq!(source.content.size, target.content.size);
    }

    #[test]
    fn shared_origin_master_rotation_moves_along_the_contained_axis() {
        let shared_origin = (0, 0);
        let left = LayoutRect::new(shared_origin, (400, 800));
        let top = LayoutRect::new(shared_origin, (800, 400));
        let top_content = top.inset(4);

        let (left_to_top, top_target) =
            reposition_geometry(&LayoutRepositionPolicy::Fallback, left, top, top_content);
        assert_eq!(left_to_top.outer, LayoutRect::new((0, 200), (800, 400)));
        assert_eq!(left_to_top.content, LayoutRect::new((4, 204), (792, 392)));
        assert_eq!(top_target.outer, top);
        assert_ne!(left_to_top, top_target);

        let left_content = left.inset(4);
        let (top_to_left, left_target) =
            reposition_geometry(&LayoutRepositionPolicy::Fallback, top, left, left_content);
        assert_eq!(top_to_left.outer, LayoutRect::new((200, 0), (400, 800)));
        assert_eq!(top_to_left.content, LayoutRect::new((204, 4), (392, 792)));
        assert_eq!(left_target.outer, left);
        assert_ne!(top_to_left, left_target);
    }

    #[test]
    fn position_only_drop_moves_final_size_from_the_released_overlay() {
        let released_overlay = LayoutRect::new((540, 140), (300, 584));
        let new_stack = LayoutRect::new((316, 300), (476, 292));
        let new_content = LayoutRect::new((320, 304), (468, 284));

        assert!(matches!(
            resize_content_path(
                ResizeGeometry {
                    outer: released_overlay,
                    content: released_overlay.inset(4),
                },
                ResizeGeometry {
                    outer: new_stack,
                    content: new_content,
                },
            ),
            ResizeContentPath::Mixed(_)
        ));

        let (source, target) = reposition_geometry(
            &LayoutRepositionPolicy::ForceMouseDrop {
                view_id: crate::desktop::ViewId::for_test(1),
                source_location: released_overlay.location,
                cross_output: false,
            },
            released_overlay,
            new_stack,
            new_content,
        );
        assert_eq!(source.outer, LayoutRect::new((540, 140), (476, 292)));
        assert_eq!(source.content, LayoutRect::new((544, 144), (468, 284)));
        assert_eq!(target.outer, new_stack);
        assert_eq!(target.content, new_content);
        assert_eq!(source.outer.size, target.outer.size);
        assert_eq!(source.content.size, target.content.size);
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
        // The desktop stacks a floating window above every tiled one.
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
