use std::time::Duration;

use crate::{desktop::ViewId, layout::LayoutRect};
use tracing::debug;

use super::{
    ShellState,
    motion::{GeometryMotion, MotionOutputs},
    movement::{MoveGeometry, WindowMovement},
    resize::{ResizeEnd, ResizeGeometry, ResizeVisual, WindowResize, resize_samples_source_frame},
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
    /// True when this member carries its complete final size from its source
    /// origin instead of resizing out of a captured image of that source.
    ///
    /// Two facts put a member here, and both are properties of the member
    /// rather than decisions about the round: it is the window a pointer
    /// release dropped, or the renderer can hold no image of its source.
    translates_final_size: bool,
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

    /// The logical output this keyboard move is reversing or departing from.
    ///
    /// An interrupted crossing motion still identifies the output where its
    /// previous leg began. The new leg must instead own the output the window
    /// has logically reached, or a reversal can name the same output as both
    /// ends and disappear from the other side of the seam.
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
    /// carrying across the seam.
    ///
    /// It is the one member of its round whose source and destination are on
    /// different outputs, so it is the only one the output-transfer and
    /// multi-output rules below exist for.
    fn migrates_across_outputs(&self, view_id: ViewId) -> bool {
        matches!(self, Self::KeyboardOutputMove { view_id: owner, .. } if *owner == view_id)
    }

    fn permits_output_transfer(&self, view_id: ViewId, source: &str, target: Option<&str>) -> bool {
        self.migrates_across_outputs(view_id) && target.is_some_and(|target| target != source)
    }

    /// True for the window a pointer release dropped, which is the only member
    /// of that batch that genuinely translates a position-only object.
    ///
    /// Its last frame came from the direct-move overlay rather than from a slot
    /// the renderer captured, so it has no source snapshot to interpolate and
    /// must carry its complete final size from the release origin. Its
    /// survivors are ordinary same-output relayout members with a captured
    /// source, and reading this as a batch decision made every one of them jump
    /// to its final size at its old origin and then slide - which is a resize
    /// anchored wherever the old slot happened to start rather than where the
    /// geometry actually moved.
    fn owns_position_only_object(&self, view_id: ViewId) -> bool {
        matches!(self, Self::ForceMouseDrop { view_id: owner, .. } if *owner == view_id)
    }

    /// True while this member's motion may only be drawn on its own output.
    ///
    /// An ordinary layout motion is display-owned by the output pacing it, so
    /// curve overshoot cannot enter a neighbour. The two motions that
    /// deliberately cross the seam are not: the keyboard output move, and the
    /// motion continuing a drop that changed a window's output. The dropped
    /// window was drawn on both sides of the seam right up to the button
    /// release - a drag is direct manipulation and nothing confines it - so
    /// confining what continues it made the half on the source output vanish
    /// in the frame the button came up.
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
    /// Set when this candidate took over a window that was still opening.
    pub(super) residual: Option<super::resize::ResizeResidual>,
    /// True when this member's client is recomposing its content because its
    /// fullscreen state changed in this round.
    ///
    /// A property of the member rather than a decision about the round, for the
    /// same reason `translates_final_size` is: a coalesced round may carry one
    /// window entering fullscreen beside ordinary survivors, and only the one
    /// changing state has two different pictures for its ends. See
    /// `recomposing_views`.
    pub(super) recomposes: bool,
}

impl ReadyRelayoutCandidate {
    /// True when this candidate's slot actually moves or changes size, which
    /// is what makes it a relayout member and what supersedes any opening the
    /// view still owns.
    pub(super) fn changes_geometry(&self) -> bool {
        self.source_outer != self.target_outer || self.source_content != self.target_content
    }
}

#[derive(Default)]
pub(super) struct RelayoutBatch {
    source_order: Vec<ViewId>,
    target_order: Vec<ViewId>,
    members: Vec<ViewId>,
    workspace_cover: Option<WorkspaceCoverTransition>,
}

/// One view retained under a growing cover, and the rectangle it was drawn at.
///
/// The geometry travels with the transition rather than being read from the
/// presented sample when the scene draws it. This view has no motion of its
/// own - being retained is precisely the statement that it is not moving - so
/// that sample is its only other source, and by the time the cover is
/// animating the sample describes where the desktop has moved it to, not where
/// it was. It was then drawn at the cover's own rectangle out of a buffer that
/// could not fill it, which is the flicker behind a growing monocle window.
///
/// Three attempts to fix that by changing when samples are dropped each broke
/// something further away, because that lifetime is shared with close,
/// minimize, restore and every workspace switch. See
/// `plan/LAYOUT-OCCLUSION-ANIMATION.md` section 7.1. The rectangle belongs to
/// the transition that retained it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RetainedBackground {
    pub(super) view_id: ViewId,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct WorkspaceCoverTransition {
    pub(super) view_id: ViewId,
    pub(super) entering: bool,
    pub(super) retained_background: Vec<RetainedBackground>,
}

impl WorkspaceCoverTransition {
    fn retained_ids(&self) -> Vec<ViewId> {
        self.retained_background
            .iter()
            .map(|retained| retained.view_id)
            .collect()
    }
}

pub(super) enum ReadyRelayoutTopology {
    Stable,
    Unsafe,
    WorkspaceCover(WorkspaceCoverTransition),
}

impl ShellState {
    /// Prepares one coherent geometry sample for every member of the active
    /// relayout.
    ///
    /// A cross-output round contains the migrating window and the neighbours
    /// reflowing around it. Sampling those members from their individual
    /// output predictions gives adjacent edges different progress values:
    /// they overlap in one direction and open an oversized gap in the other.
    /// Actual monotonic time is shared by the compositor turn, so it preserves
    /// the arrangement while whichever output is fastest can still drive it.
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

    /// Accepts a coordinated sample only when every live member has one.
    ///
    /// Accepting members from separate output completions recreates the same
    /// geometry skew on the following compositor turn, even if preparation
    /// used one timestamp. The renderer built one scene from this sample, so
    /// its geometry becomes the batch's accepted presentation atomically.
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

    pub(super) fn begin_ready_relayout(
        &mut self,
        source_order: Vec<ViewId>,
        target_order: Vec<ViewId>,
        candidates: Vec<ReadyRelayoutCandidate>,
        topology: ReadyRelayoutTopology,
        covering_ready: bool,
        layout_reposition: LayoutRepositionPolicy,
    ) -> bool {
        let (topology_changed, workspace_cover) = match topology {
            ReadyRelayoutTopology::Stable => (false, None),
            ReadyRelayoutTopology::Unsafe => (true, None),
            ReadyRelayoutTopology::WorkspaceCover(transition) => (false, Some(transition)),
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
                .map(|primitive| {
                    // Only the window a pointer release dropped carries a
                    // complete final-size object, and only where it would
                    // otherwise have submitted a source frame: a resize whose
                    // destination frame covers its whole path never samples the
                    // source. Asking it of every member instead is what made a
                    // drop onto an empty workspace jump to the full output size
                    // at the release point, hang off the bottom-right of the
                    // screen, and then slide into place.
                    let translates_final_size =
                        member_carries_final_size_object(&layout_reposition, candidate.id)
                            && member_samples_source_frame(&candidate);
                    RelayoutMember {
                        primitive: if translates_final_size {
                            RelayoutPrimitive::Move
                        } else {
                            primitive
                        },
                        candidate,
                        translates_final_size,
                    }
                })
            })
            .collect::<Vec<_>>();
        // The window a pointer grab is dragging is not one of this round's to
        // move; see `ShellState::motion_owned_by_pointer_grab`. Its target is
        // wherever the pointer holds it, so it changes with every motion event
        // and it qualifies as a candidate on every round the drag stages.
        // Animating it would give it a second, stale source to travel from and
        // fight the pointer for the rest of the grab.
        let dragged = self.motion_owned_by_pointer_grab();
        let changed = changed
            .into_iter()
            .filter(|member| Some(member.candidate.id) != dragged)
            .collect::<Vec<_>>();
        // Nor is a window whose client is recomposing its content for a new
        // fullscreen state. The resize primitive interpolates between two
        // frames of one picture, and this member's ends are two pictures, so
        // it takes its target directly. The round still holds the presentation
        // until its buffer covers that target, which is what keeps the change
        // free of a flash; only the cosmetic travel is dropped.
        let changed = changed
            .into_iter()
            .filter(|member| !member.candidate.recomposes)
            .collect::<Vec<_>>();
        if changed.is_empty() {
            debug!("relayout admission skipped because no displayed source geometry changed");
            self.settle_window_relayout();
            return false;
        }

        // A member the round cannot animate is placed directly, exactly as the
        // dragged, migrating and recomposing ones above are. Reading it as a
        // decision about the round instead is what let one window leaving for
        // another output settle every window it left behind: that window has to
        // migrate immediately by the cross-output rule, and its siblings still
        // have the reflow the user is actually watching. The transaction
        // already draws this line one layer down, where a participant whose
        // destination is outside the visible presentation is deliberately not
        // fenced; admission had simply not followed it up.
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
                    self.desktop.is_visible(candidate.id),
                )
                .map(|reason| {
                    // The arguments the decision was actually made from, not
                    // values re-derived beside it. Logging `presented_output_name`
                    // here instead of `candidate.source_output` produced a line
                    // showing the two outputs equal on a member the check had
                    // just rejected for differing - which is impossible, and cost
                    // a round to notice was the diagnostic's fault rather than
                    // the compositor's.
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
            // The reason alone has never been enough to act on. `OutputTransfer`
            // means this member is presented on an output its target is not on,
            // and which two outputs those are - plus whether a crossing is still
            // in flight to carry it - is what separates a stale presented
            // sample from a policy that should have named the view.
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

        // How many outputs the batch touches is not a property of the round.
        // Every member declares the outputs its own motion owns: a confined one
        // is hard-clipped to the output pacing it, and the single member the
        // policy permits to cross owns exactly its pair. `ineligible_member`
        // already removes a member that would change output without that
        // permission, so counting distinct outputs across the batch only
        // rejected rounds that were correct. It rejected a common one: chaining
        // a move onto a third monitor while the first two are still reflowing
        // makes a three-output batch of one crossing member and confined
        // survivors, and the whole round settled - the window appeared at its
        // destination instantly with every sibling animation cancelled.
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
            changed.iter().any(|member| member.translates_final_size),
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
                // The rejected candidate geometry is the only way to tell a
                // mixed-axis source from an output or visibility rejection
                // without another instrumented build.
                candidates = ?changed
                    .iter()
                    .map(|member| (
                        member.candidate.id,
                        member.candidate.source_content.size,
                        member.candidate.target_content.size,
                        member.primitive,
                        member.translates_final_size,
                    ))
                    .collect::<Vec<_>>(),
                "relayout admission selected the immediate fallback"
            );
            self.settle_window_relayout();
            return false;
        };
        let natural_enabled = !position_only;

        // A natural mixed batch uses the resize timeline and snapshot primitive
        // for every member. If an explicit layout change cannot preserve one
        // frozen natural-size image, the bounded fallback keeps final ready
        // windows at their natural size and translates only their position.
        let generation = self.next_generation();
        let spec = if natural_enabled && needs_resize {
            resize_spec
        } else {
            move_spec
        };
        let expected_members = changed
            .iter()
            .filter(|member| {
                !(position_only || member.translates_final_size) || {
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
        // Which members are still crossing a seam, read before the loop below
        // clears the motions that know it. `continuing_crossing` answers from
        // the live motion, so asking it after the clear can only ever say
        // `None`: a window half way across the seam was then confined to the
        // output it was leaving, so the monitor it was arriving at drew
        // nothing until the motion ended - an empty reserved slot, and the
        // window appearing in it all at once. The next round then found that
        // motion declaring no crossing, judged the view to be changing output
        // on its own, and placed it directly.
        //
        // Admission above reads the same fact at line-of-sight range, before
        // anything is cleared; this is the one caller that has to remember it.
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
        // A member that carries its complete final size instead of resizing
        // out of an image of its source has lost its resize animation, which
        // is invisible in a frame: it arrives at the right size, just
        // instantly, while its siblings travel. Name it for the same reason
        // every other dropped animation is named.
        let degraded = changed
            .iter()
            .filter(|member| member.translates_final_size)
            .map(|member| member.candidate.id)
            .collect::<Vec<_>>();
        if !degraded.is_empty() {
            debug!(
                ?degraded,
                ?layout_reposition,
                "relayout members translate their final size; no source image"
            );
        }
        let mut members = Vec::with_capacity(changed.len());
        for RelayoutMember {
            candidate,
            primitive,
            translates_final_size,
        } in changed
        {
            let position_geometry = (position_only || translates_final_size).then(|| {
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
            // The outputs this motion owns, named here rather than read by the
            // scene from the presented sample: every capture rewrites that
            // sample from the motion's source output, so a coalesced round
            // capturing mid-flight would take a crossing transition off the
            // monitor it is arriving at.
            // The same fact the admission and primitive checks above read: a
            // window half way across the seam owns both sides for the rest of
            // its crossing whatever this round's policy says, and confining it
            // would delete the half still drawn on the output it is leaving.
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
            // This relayout takes presentation ownership from an interrupted
            // zoom. Its source geometry and renderer cache already describe
            // the last accepted zoom frame, so the opening owner must not
            // continue pacing or apply its transform a second time.
            view.open_fade = None;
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
            // Every other rejection above says why. This one settled silently,
            // which made a whole round losing its animation indistinguishable
            // from one that was never asked to animate - the two log lines a
            // report of "the animation just stopped" has to be told apart by.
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
        let batch = RelayoutBatch {
            source_order,
            target_order,
            members,
            workspace_cover,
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
    /// view except the one [`ShellState::motion_owned_by_pointer_grab`] names.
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

    /// True while this view may only be drawn on the output it is presented on.
    ///
    /// A live motion answers for itself whichever kind it is; between rounds
    /// the retained presentation answers instead, so an interrupted motion
    /// keeps its boundary until the next owner replaces it.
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
        let retained = batch
            .workspace_cover
            .as_ref()
            .filter(|transition| transition.entering)
            .map(WorkspaceCoverTransition::retained_ids)
            .unwrap_or_default();
        Some(compose_relayout_order(
            &batch.source_order,
            &batch.target_order,
            &overlay,
            &retained,
            false,
        ))
    }

    /// Where a view retained under a growing cover should be drawn.
    ///
    /// Answered before the presented sample, which by now describes where the
    /// desktop has moved this view to rather than where it was; see
    /// [`RetainedBackground`].
    pub(super) fn retained_cover_geometry(
        &self,
        view_id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect)> {
        self.visual_batch()?
            .workspace_cover
            .as_ref()
            .filter(|transition| transition.entering)?
            .retained_background
            .iter()
            .find(|retained| retained.view_id == view_id)
            .map(|retained| (retained.outer, retained.content))
    }

    /// Retained cover backgrounds are display-only. Input follows the logical
    /// target membership, so a sibling retained under the growing cover cannot
    /// receive pointer focus or clicks. That holds for a layout cover exactly
    /// as it does for a maximized one: the sibling is a picture of where it
    /// was, and the desktop has already stopped presenting it.
    pub(super) fn workspace_cover_input_order(&self) -> Option<Vec<ViewId>> {
        let batch = self.visual_batch()?;
        batch
            .workspace_cover
            .as_ref()
            .map(|_| batch.target_order.clone())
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
    translating: bool,
) -> Option<bool> {
    match policy {
        LayoutRepositionPolicy::Disabled => natural_available.then_some(false),
        // A member carrying a complete final-size object needs the move
        // primitive whichever way this goes, so the batch cannot be admitted
        // without it. A drop whose window resizes out of its release rectangle
        // has no such member and is an ordinary batch.
        LayoutRepositionPolicy::ForceMouseDrop { .. } if translating => {
            position_only_available.then_some(!natural_available)
        }
        // A surviving batch is ordinary same-output relayout, so it prefers the
        // natural primitive exactly like the bounded fallback does.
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

/// True when this member's resize submits an image of its source rectangle.
///
/// The renderer crops one complete client frame per pixel, so a path the
/// destination frame covers whole is drawn entirely out of the frame the client
/// has already committed at the target size.
fn member_samples_source_frame(candidate: &ReadyRelayoutCandidate) -> bool {
    resize_samples_source_frame(
        ResizeGeometry {
            outer: candidate.source_outer,
            content: candidate.source_content,
        },
        ResizeGeometry {
            outer: candidate.target_outer,
            content: candidate.target_content,
        },
    )
}

/// True when this member travels as a complete final-size object rather than
/// resizing out of an image of where it came from.
///
/// Only the window a pointer release dropped does. Its last frame came from
/// the direct-move overlay rather than from a slot anything captured, so there
/// is no image of its release rectangle anywhere and never will be.
///
/// Whether the renderer happens to hold an image of some other member's source
/// is deliberately not asked here. It was, by containment - a source rectangle
/// hanging over an output edge was treated as unrenderable - and that removed
/// the resize animation from exactly the window the user was moving: a window
/// interrupted half way across the seam straddles both monitors, so the next
/// round on the destination found its source uncontained and gave it its final
/// size in one frame while every sibling travelled. Containment was never the
/// question either. An entry's clip belongs to the monitor that drew the
/// frame, not to the view's image, and `render_content` no longer applies it,
/// so a straddling window's own entry covers it whole. A member whose image
/// genuinely does not exist - one that transited an output without ever
/// settling on it - is answered by the renderer, which animates it from its
/// destination frame instead of failing.
fn member_carries_final_size_object(policy: &LayoutRepositionPolicy, view_id: ViewId) -> bool {
    policy.owns_position_only_object(view_id)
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

/// Why one candidate cannot travel, when it cannot.
///
/// Each variant is a property of that member alone, which is why it removes
/// that member rather than the round.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MemberIneligibility {
    /// A rectangle with a non-positive extent cannot be interpolated.
    DegenerateGeometry,
    /// This member changes output, and this round's policy does not carry it.
    OutputTransfer,
    /// Not part of the visible presentation, so it has nothing to animate.
    NotVisible,
}

fn ineligible_member(
    source: ResizeGeometry,
    target: ResizeGeometry,
    ownership_is_valid: bool,
    visible: bool,
) -> Option<MemberIneligibility> {
    // Visibility is asked first because it subsumes the rest: an undrawn
    // window's geometry and output ownership are moot, and "not drawn" is the
    // answer a log reader wants rather than whichever later check also failed.
    if !visible {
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

/// True when this member may be presented on an output its target is not on.
///
/// Authority normally comes from the round's policy, which names the one view
/// permitted to change output. A migration already in flight is the other
/// source of it: a window still crossing the seam is presented on the output it
/// is leaving while the desktop has already assigned it the one it is arriving
/// at, so the round that interrupts it - an ordinary reorder on the
/// destination, changing no output and therefore carrying no policy - finds it
/// in exactly that state. Refusing it there placed the one window the user was
/// moving directly while its neighbours animated around it.
///
/// Its source rectangle straddles the seam, so the image it resizes out of is
/// its own entry on the output it is drawn on rather than a fresh crop of a
/// rectangle that fits; see `member_carries_final_size_object`.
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

/// A position-only fallback normally starts the complete final-size object at
/// the old slot origin. Adjacent master positions can share that origin while
/// changing aspect ratio, which would otherwise make the owner appear at its
/// endpoint immediately. On only those explicit layout operations, center the
/// final-size proxy along each axis where it fits inside the old slot. The
/// growing axis keeps the shared edge, so the complete object stays bounded by
/// the old/final slot union and translates without stretching. Pointer drops
/// retain their exact release origin.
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
    overlay: &[ViewId],
    retained_background: &[ViewId],
    source_pending: bool,
) -> Vec<ViewId> {
    if source_pending {
        return source.to_vec();
    }
    overlay
        .iter()
        .copied()
        .chain(target.iter().copied().filter(|id| !overlay.contains(id)))
        .chain(
            retained_background
                .iter()
                .copied()
                .filter(|id| !overlay.contains(id) && !target.contains(id)),
        )
        .collect()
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
        live_or_retained_output_exclusive, member_carries_final_size_object, reposition_geometry,
        resize_samples_source_frame, select_relayout_admission,
    };
    use crate::shell::resize::{ResizeContentPath, ResizeGeometry, resize_content_path};
    use crate::{desktop::DesktopState, layout::LayoutRect};

    /// Only the dropped window of a pointer release owns a position-only
    /// object. Reading that as a batch decision gave every survivor its final
    /// size at its old slot origin and then slid it into place, which anchors
    /// the resize wherever the old slot started rather than where the geometry
    /// actually moved: dropping onto the left made the survivor shrink leftward
    /// and then travel right.
    /// A member that cannot travel removes itself, never the round. Reading it
    /// as a decision about the round let one window leaving for a hidden
    /// workspace settle every window it left behind - a whole workspace of
    /// animation lost to a window that was not even drawn.
    #[test]
    fn an_ineligible_member_is_a_property_of_that_member_alone() {
        let rect = |width, height| ResizeGeometry {
            outer: LayoutRect::new((0, 0), (width, height)),
            content: LayoutRect::new((0, 0), (width, height)),
        };
        let (source, target) = (rect(100, 100), rect(200, 100));
        // The ordinary member of a reflow: visible, positive, staying put.
        assert_eq!(ineligible_member(source, target, true, true), None);
        // Not drawn, so it has nothing to animate and settles nobody else.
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
        // later check also failed, so the log names the cause a reader needs.
        assert_eq!(
            ineligible_member(rect(0, 100), target, false, false),
            Some(MemberIneligibility::NotVisible)
        );
    }

    #[test]
    fn only_the_dropped_window_of_a_pointer_release_translates_a_final_size_object() {
        let dropped = crate::desktop::ViewId::for_test(1);
        let survivor = crate::desktop::ViewId::for_test(2);
        let force = LayoutRepositionPolicy::ForceMouseDrop {
            view_id: dropped,
            source_location: (600, 160),
            cross_output: false,
        };
        assert_eq!(
            select_relayout_admission(true, true, &LayoutRepositionPolicy::Disabled, false),
            Some(false)
        );
        assert_eq!(
            select_relayout_admission(true, true, &LayoutRepositionPolicy::Fallback, false),
            Some(false)
        );
        // The survivors of a drop are ordinary same-output relayout members, so
        // the batch resizes naturally and only the dropped window carries a
        // final-size object from its release origin.
        assert_eq!(
            select_relayout_admission(true, true, &force, true),
            Some(false)
        );
        assert!(force.owns_position_only_object(dropped));
        assert!(!force.owns_position_only_object(survivor));
        assert!(!LayoutRepositionPolicy::Disabled.owns_position_only_object(dropped));
        assert!(!LayoutRepositionPolicy::Fallback.owns_position_only_object(dropped));
        assert!(
            !LayoutRepositionPolicy::KeyboardOutputMove {
                view_id: dropped,
                source_output: "DP-1".to_owned(),
            }
            .owns_position_only_object(dropped)
        );
        assert_eq!(
            select_relayout_admission(false, true, &LayoutRepositionPolicy::Fallback, false),
            Some(true)
        );
        // Position-only is still the whole batch's bounded fallback when the
        // natural primitive is unavailable, and the dropped window always needs
        // the move primitive, so the batch cannot be admitted without it.
        assert_eq!(
            select_relayout_admission(false, true, &force, true),
            Some(true)
        );
        // A drop whose window still translates a final-size object needs the
        // move primitive; one that resizes out of its release rectangle does
        // not, and is admitted as the ordinary batch it is.
        assert_eq!(select_relayout_admission(true, false, &force, true), None);
        assert_eq!(
            select_relayout_admission(true, false, &force, false),
            Some(false)
        );
        assert_eq!(select_relayout_admission(false, false, &force, true), None);
    }

    #[test]
    fn a_keyboard_output_move_carries_its_own_window_and_animates_survivors_naturally() {
        let moved = crate::desktop::ViewId::for_test(1);
        let survivor = crate::desktop::ViewId::for_test(2);
        let policy = LayoutRepositionPolicy::KeyboardOutputMove {
            view_id: moved,
            source_output: "DP-1".to_owned(),
        };
        // The migrating window travels with its survivors rather than placing
        // directly; only it may change output inside the round.
        assert!(policy.migrates_across_outputs(moved));
        assert!(!policy.migrates_across_outputs(survivor));
        assert!(!LayoutRepositionPolicy::Fallback.migrates_across_outputs(moved));
        // A surviving batch resizes naturally instead of translating a
        // final-size object from a slot it never occupied.
        assert_eq!(
            select_relayout_admission(true, true, &policy, false),
            Some(false)
        );
        // Position-only remains the bounded fallback when natural is not
        // representable, and a pointer drop's survivors resize naturally just
        // like these do.
        assert_eq!(
            select_relayout_admission(false, true, &policy, false),
            Some(true)
        );
        assert_eq!(
            select_relayout_admission(
                true,
                true,
                &LayoutRepositionPolicy::ForceMouseDrop {
                    view_id: moved,
                    source_location: (1_920, 120),
                    cross_output: true,
                },
                true
            ),
            Some(false)
        );
    }

    /// Output ownership belongs to each member, never to the batch. Only the
    /// one view the policy names may change output; every other member is
    /// confined to its own, however many outputs the batch happens to touch.
    /// Counting distinct outputs across the round instead cancelled a whole
    /// reflow whenever a move was chained onto a third monitor.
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
        // Both deliberate seam crossings stay visible on both sides while they
        // run, and only for the window that crosses. A drop that stayed on its
        // own output is an ordinary confined motion.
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

    /// An interrupted crossing is admitted and resizes like any other member.
    ///
    /// The round that interrupts it changes no output, so it carries no policy
    /// at all: authority to be presented off its target's output comes from the
    /// crossing still in flight. Its source rectangle straddles the seam, which
    /// is not a reason to hand it its final size in one frame - that is what a
    /// pointer drop needs, because nothing ever imaged its release rectangle,
    /// and it was the only visible effect of a rule that fired here instead.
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
        assert!(!member_carries_final_size_object(&policy, crossing));
        assert!(member_carries_final_size_object(
            &LayoutRepositionPolicy::ForceMouseDrop {
                view_id: crossing,
                source_location: (600, 160),
                cross_output: false,
            },
            crossing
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

    /// A drop onto an empty workspace grows into the whole output, and the
    /// destination frame covers that whole path, so the renderer never asks for
    /// an image of where the window came from.
    ///
    /// The direct-move overlay leaves no such image, and asking for one anyway
    /// made the dropped window carry its complete final size from the release
    /// point: it jumped to full-output size mid-screen, hung off the bottom
    /// right of the display, and then slid into place. Shrinking and mixed
    /// paths do submit that frame and still translate.
    #[test]
    fn a_drop_growing_into_an_empty_workspace_resizes_from_its_release_rectangle() {
        let released = ResizeGeometry {
            outer: LayoutRect::new((320, 200), (640, 400)),
            content: LayoutRect::new((324, 204), (632, 392)),
        };
        let whole_output = ResizeGeometry {
            outer: LayoutRect::new((0, 0), (1280, 800)),
            content: LayoutRect::new((4, 4), (1272, 792)),
        };
        assert!(!resize_samples_source_frame(released, whole_output));
        assert!(resize_samples_source_frame(whole_output, released));
        assert!(resize_samples_source_frame(
            released,
            ResizeGeometry {
                outer: LayoutRect::new((0, 0), (1280, 300)),
                content: LayoutRect::new((4, 4), (1272, 292)),
            },
        ));
    }

    #[test]
    fn opposing_axis_tiled_drop_moves_final_size_from_the_released_overlay() {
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
            compose_relayout_order(&source, &target, &[], &[], true),
            source
        );
        assert_eq!(
            compose_relayout_order(&source, &target, &[first, third], &[], false),
            [first, third, second]
        );
        assert_eq!(
            compose_relayout_order(&source, &target, &[], &[], false),
            target
        );
        assert_eq!(
            compose_relayout_order(&source, &[third], &[third], &[first, second], false),
            [third, first, second]
        );
    }
}
