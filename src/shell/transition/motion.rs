//! One geometry motion per view.
//!
//! Movement and resize were two state machines with the same shape: a phase
//! that starts at the source, runs a timeline, and finishes at the target; a
//! pending sample the renderer prepares; an accepted sample it settles on; and
//! the generation, output, spec and damage bookkeeping around them. They were
//! never simultaneous for one view - a relayout gives each member either a
//! translation or a resize, never both - so the pair was a `MotionKind` written
//! out twice.
//!
//! Two copies of a timing machine drift. This one already had: the resize copy
//! grew a `Held` phase that movement never received, so holding a presentation
//! froze one family and not the other.
//!
//! The shared machine lives in [`MotionCore`]; only the geometry each kind
//! interpolates differs.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::animation::{AnimationFrameSample, Timeline, TransitionGeneration};
use crate::desktop::ViewId;
use crate::layout::LayoutRect;

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) enum MotionPhase {
    Source,
    Running(Timeline),
    /// Frozen at its accepted sample while a newer round takes ownership.
    ///
    /// It carries the phase it was frozen from, because a capture that turns
    /// out to install no round has to give the motion back rather than leave
    /// it stopped: see [`MotionCore::resume`].
    Held(Option<Timeline>),
}

/// What accepting one prepared frame did to the motion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum MotionAccept {
    /// The sample belonged to a superseded generation, or none was pending.
    Rejected,
    /// The timeline is now running, or continues to run.
    Running,
    /// The motion reached its target and should be retired.
    Endpoint,
}

/// Timing, identity and damage bookkeeping shared by every geometry motion.
pub(in crate::shell) struct MotionCore {
    generation: TransitionGeneration,
    output_name: String,
    spec: sweets_config::AnimationSpec,
    phase: MotionPhase,
    damage_id: Id,
    damage_commit: CommitCounter,
    /// The latest time this motion has already been interpolated for.
    ///
    /// Progress is a function of this time, so it must never go backwards.
    /// Each output predicts its own next presentation independently, and on a
    /// 60 Hz monitor beside a 144 Hz one those predictions interleave and
    /// reverse - the sample time was observed running backwards by up to 6 ms
    /// dozens of times in one move, which walks the window backwards just as
    /// often.
    sampled_through: Option<Duration>,
    /// Which outputs this motion owns while it runs. See [`MotionOutputs`].
    ///
    /// Which kind of motion carries it does not change the answer, so it lives
    /// here rather than on one of them.
    outputs: MotionOutputs,
    /// True when this motion advances with every member of one relayout rather
    /// than from an output-local presentation prediction.
    coordinated_relayout: bool,
    /// Which member of a crossing pair currently advances the one shared
    /// sample. False names the source; true names the destination.
    ///
    /// This changes only when one output contains strictly more of the drawn
    /// window than the other. Keeping it on ties prevents a half-on-each seam
    /// sample from alternating clocks.
    pacing_destination: bool,
}

/// Which outputs one motion owns while it runs.
///
/// A motion carries this itself rather than letting the scene read it from the
/// presented sample. Every capture rewrites that sample from the motion's
/// *source* output, so a coalesced round capturing mid-flight took a crossing
/// transition off the monitor it was arriving at for one frame - long enough to
/// retire the image that monitor had already prepared, and to leave it
/// re-preparing 50 ms later against a commit that no longer covered.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum MotionOutputs {
    /// Only the output pacing it, so curve overshoot cannot enter a neighbour.
    #[default]
    Confined,
    /// Its own output and the one it is travelling to.
    ///
    /// Both own it for its whole run rather than from the frame its rectangle
    /// reaches them, because each holds the window's pixels at its own density
    /// and a late joiner would prepare from a different client frame than its
    /// neighbour is already drawing.
    Crossing(String),
    /// Wherever its geometry reaches.
    ///
    /// A drag is direct manipulation and nothing confines it, so the residual
    /// that centres a dragged window under the pointer has no destination
    /// output to name - it is drawn on every output the drag crosses.
    Unconfined,
}

impl MotionOutputs {
    /// True while the motion may only be drawn on the output pacing it.
    pub(crate) const fn is_confined(&self) -> bool {
        matches!(self, Self::Confined)
    }

    /// True while a motion pacing `source` is also drawn on `output_name`.
    ///
    /// Every per-output question about a motion - does this output pace it,
    /// prepare its sample, accept its frame, or stop scanning out for it - is
    /// this question. Asking where the motion *started* instead left the
    /// monitor a window was arriving at unpaced: it redrew only when something
    /// else happened to damage it, so the travel arrived in a few large steps
    /// while the compositor's frame rate never moved.
    pub(crate) fn draw_on(&self, source: &str, output_name: &str) -> bool {
        source == output_name || self.crossing_to() == Some(output_name)
    }

    /// The output a crossing motion is travelling to.
    pub(crate) fn crossing_to(&self) -> Option<&str> {
        match self {
            Self::Crossing(output) => Some(output),
            Self::Confined | Self::Unconfined => None,
        }
    }
}

impl MotionCore {
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        output_name: String,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            generation,
            output_name,
            spec,
            phase: MotionPhase::Source,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
            sampled_through: None,
            outputs: MotionOutputs::Confined,
            coordinated_relayout: false,
            pacing_destination: false,
        }
    }

    pub(in crate::shell) const fn coordinate_relayout(&mut self) {
        self.coordinated_relayout = true;
    }

    pub(in crate::shell) const fn is_coordinated_relayout(&self) -> bool {
        self.coordinated_relayout
    }

    pub(in crate::shell) fn set_outputs(&mut self, outputs: MotionOutputs) {
        self.outputs = outputs;
    }

    pub(in crate::shell) fn outputs(&self) -> &MotionOutputs {
        &self.outputs
    }

    /// Chooses the clock belonging to the output that currently contains more
    /// of a crossing window. Equal occupancy retains the existing choice so a
    /// seam-straddling window cannot switch back and forth within one frame.
    pub(in crate::shell) const fn update_pacing_output(
        &mut self,
        source_area: i64,
        destination_area: i64,
    ) {
        if !matches!(self.outputs, MotionOutputs::Crossing(_)) {
            self.pacing_destination = false;
        } else if destination_area > source_area {
            self.pacing_destination = true;
        } else if source_area > destination_area {
            self.pacing_destination = false;
        }
    }

    /// True when `output_name` supplies this motion's presentation timestamp.
    pub(in crate::shell) fn paced_by(&self, output_name: &str) -> bool {
        self.pacing_output() == output_name
    }

    /// The output this motion is currently presented on.
    ///
    /// `output_name` is where the motion *started* and never changes, so a
    /// crossing motion keeps naming the monitor it is leaving for its whole
    /// run. Every capture writes the presented sample from this, and the sample
    /// is what admission later compares against the desktop: a window that
    /// crossed would be recorded as still presented on its old output, and the
    /// next round - carrying no policy, because it moves nothing across
    /// outputs - would judge it to be changing output and place it directly.
    /// That is a window snapping while its neighbours animate, on the third of
    /// three moves, once the crossing that would have excused it has ended.
    pub(in crate::shell) fn pacing_output(&self) -> &str {
        if self.pacing_destination
            && let Some(destination) = self.outputs.crossing_to()
        {
            destination
        } else {
            &self.output_name
        }
    }

    /// True while this motion may only be drawn on [`Self::output_name`].
    pub(in crate::shell) const fn exclusive_output(&self) -> bool {
        self.outputs.is_confined()
    }

    pub(in crate::shell) const fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(in crate::shell) const fn is_source_phase(&self) -> bool {
        matches!(self.phase, MotionPhase::Source)
    }

    pub(in crate::shell) const fn is_held(&self) -> bool {
        matches!(self.phase, MotionPhase::Held(_))
    }

    pub(in crate::shell) fn hold(&mut self) {
        self.phase = MotionPhase::Held(match self.phase {
            MotionPhase::Running(timeline) => Some(timeline),
            MotionPhase::Source => None,
            MotionPhase::Held(timeline) => timeline,
        });
    }

    /// Gives a held motion back to its own clock.
    ///
    /// A capture freezes every live motion so the round it is about to install
    /// can take them over. When no round follows - the action turned out to be
    /// a no-op - nothing else ever will: a held motion prepares no sample, so
    /// it asks for no frame, and with no active or queued round there is no
    /// timeout and nothing to settle it. The desktop then stays at the sample
    /// it was frozen on. Resuming on the original timeline is what makes that
    /// capture invisible, because the hold lasted one action.
    pub(in crate::shell) fn resume(&mut self) -> bool {
        let MotionPhase::Held(timeline) = self.phase else {
            return false;
        };
        self.phase = match timeline {
            Some(timeline) => MotionPhase::Running(timeline),
            None => MotionPhase::Source,
        };
        true
    }

    pub(in crate::shell) fn damage_id(&self) -> &Id {
        &self.damage_id
    }

    pub(in crate::shell) const fn damage_commit(&self) -> CommitCounter {
        self.damage_commit
    }

    /// Opens one frame sample.
    ///
    /// Returns the interpolation progress and whether this frame reaches the
    /// endpoint, or `None` when the motion is held and must not advance.
    pub(in crate::shell) fn begin_sample(&mut self, sampled_at: Duration) -> Option<(f64, bool)> {
        if self
            .sampled_through
            .is_some_and(|through| sampled_at <= through)
        {
            return None;
        }
        let (progress, endpoint) = match self.phase {
            MotionPhase::Source => (0.0, false),
            MotionPhase::Running(timeline) => (
                timeline.bounded_progress(sampled_at),
                timeline.is_done(sampled_at),
            ),
            MotionPhase::Held(_) => return None,
        };
        self.sampled_through = Some(sampled_at);
        self.damage_commit.increment();
        Some((progress, endpoint))
    }

    pub(in crate::shell) fn frame(&self, sampled_at: Duration) -> AnimationFrameSample {
        AnimationFrameSample::new(self.generation, sampled_at)
    }

    /// Applies one prepared frame that the renderer accepted.
    pub(in crate::shell) fn accept_frame(
        &mut self,
        frame: AnimationFrameSample,
        endpoint: bool,
    ) -> MotionAccept {
        if frame.generation() != self.generation {
            return MotionAccept::Rejected;
        }
        match self.phase {
            MotionPhase::Source => {
                let timeline = Timeline::from_config(true, 0.0, 1.0, frame.sampled_at(), self.spec)
                    .ok()
                    .flatten();
                if let Some(timeline) = timeline {
                    self.phase = MotionPhase::Running(timeline);
                    MotionAccept::Running
                } else {
                    MotionAccept::Endpoint
                }
            }
            MotionPhase::Running(_) if endpoint => MotionAccept::Endpoint,
            MotionPhase::Running(_) => MotionAccept::Running,
            MotionPhase::Held(_) => MotionAccept::Rejected,
        }
    }
}

/// The one geometry motion a view can own.
///
/// A relayout gives each member either a translation or a resize, never both,
/// so this is a kind rather than two fields. Later transition families become
/// further variants rather than further fields.
pub(in crate::shell) enum GeometryMotion {
    Move(super::movement::WindowMovement),
    Resize(super::resize::WindowResize),
}

impl GeometryMotion {
    pub(in crate::shell) fn coordinated_relayout(mut self) -> Self {
        match &mut self {
            Self::Move(movement) => movement.coordinate_relayout(),
            Self::Resize(resize) => resize.coordinate_relayout(),
        }
        self
    }

    pub(in crate::shell) const fn is_coordinated_relayout(&self) -> bool {
        match self {
            Self::Move(movement) => movement.is_coordinated_relayout(),
            Self::Resize(resize) => resize.is_coordinated_relayout(),
        }
    }

    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        match self {
            Self::Move(movement) => movement.prepare(sampled_at),
            Self::Resize(resize) => resize.prepare(sampled_at),
        }
    }

    pub(in crate::shell) fn has_pending_sample(&self) -> bool {
        match self {
            Self::Move(movement) => movement.has_pending_sample(),
            Self::Resize(resize) => resize.has_pending_sample(),
        }
    }

    pub(in crate::shell) fn accept(&mut self) -> bool {
        match self {
            Self::Move(movement) => movement.accept(),
            Self::Resize(resize) => resize.accept(),
        }
    }

    pub(in crate::shell) const fn as_move(&self) -> Option<&super::movement::WindowMovement> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Resize(_) => None,
        }
    }

    pub(in crate::shell) const fn as_move_mut(
        &mut self,
    ) -> Option<&mut super::movement::WindowMovement> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Resize(_) => None,
        }
    }

    pub(in crate::shell) const fn as_resize(&self) -> Option<&super::resize::WindowResize> {
        match self {
            Self::Resize(resize) => Some(resize),
            Self::Move(_) => None,
        }
    }

    pub(in crate::shell) const fn as_resize_mut(
        &mut self,
    ) -> Option<&mut super::resize::WindowResize> {
        match self {
            Self::Resize(resize) => Some(resize),
            Self::Move(_) => None,
        }
    }

    /// Gives this motion back to its own clock; see [`MotionCore::resume`].
    pub(in crate::shell) fn resume(&mut self) -> bool {
        match self {
            Self::Move(movement) => movement.resume(),
            Self::Resize(resize) => resize.resume(),
        }
    }

    /// The output this motion is drawing on.
    pub(in crate::shell) fn output_name(&self) -> &str {
        match self {
            Self::Move(movement) => movement.output_name(),
            Self::Resize(resize) => resize.output_name(),
        }
    }

    /// True while this motion may only be drawn on [`Self::output_name`].
    pub(in crate::shell) const fn exclusive_output(&self) -> bool {
        match self {
            Self::Move(movement) => movement.exclusive_output(),
            Self::Resize(resize) => resize.exclusive_output(),
        }
    }

    /// Which outputs this motion owns while it runs.
    pub(in crate::shell) fn outputs(&self) -> &MotionOutputs {
        match self {
            Self::Move(movement) => movement.outputs(),
            Self::Resize(resize) => resize.outputs(),
        }
    }

    pub(in crate::shell) fn update_pacing_output(
        &mut self,
        source_area: i64,
        destination_area: i64,
    ) {
        match self {
            Self::Move(movement) => movement.update_pacing_output(source_area, destination_area),
            Self::Resize(resize) => resize.update_pacing_output(source_area, destination_area),
        }
    }

    /// The outer and content rectangles the renderer last drew this view at.
    ///
    /// While a motion owns a view, this is where its pixels, its border and
    /// its backdrop effect are; the held presentation describes the topology
    /// the motion is still travelling to. The two differ by exactly the
    /// distance left to travel, so anything freezing the presentation - a
    /// close above all - has to freeze this one.
    pub(in crate::shell) fn accepted_presentation(&self) -> (LayoutRect, LayoutRect) {
        match self {
            Self::Move(movement) => movement.accepted_presentation(),
            Self::Resize(resize) => resize.accepted_presentation(),
        }
    }

    /// The endpoint this motion is travelling to
    ///
    /// Whatever ends a motion records this, never
    /// [`Self::accepted_presentation`] - see `record_motion_endpoint`
    pub(in crate::shell) const fn target_presentation(&self) -> (LayoutRect, LayoutRect) {
        match self {
            Self::Move(movement) => movement.target_presentation(),
            Self::Resize(resize) => resize.target_presentation(),
        }
    }
}

impl crate::shell::ShellState {
    /// Selects one frame clock for each live geometry motion.
    ///
    /// A seam-crossing motion is drawn on both outputs from the handoff, but it
    /// must have one geometry sample or the halves tear at different refresh
    /// rates. The output containing most of the last accepted rectangle owns
    /// that sample; exact ties retain the current clock.
    pub(crate) fn refresh_geometry_motion_pacing(&mut self) {
        let desktop = &self.desktop;
        for motion in self
            .views
            .iter_mut()
            .filter_map(|view| view.motion.as_mut())
        {
            let Some(destination) = motion.outputs().crossing_to() else {
                continue;
            };
            let source = motion.output_name();
            let geometry = motion.accepted_presentation().0;
            let source_area = desktop.output_overlap_area(source, geometry);
            let destination_area = desktop.output_overlap_area(destination, geometry);
            motion.update_pacing_output(source_area, destination_area);
        }
    }

    /// The output this view is still crossing to, when a previous round
    /// authorized that migration and the desktop still agrees with it.
    ///
    /// One question, answered once for everything that asks a per-output
    /// question about such a member: whether it may be presented off its target
    /// output, whether its motion owns both sides of the seam, and whether the
    /// renderer holds an image of where it is coming from. A held motion still
    /// answers - a capture freezes the sample, not the migration it is half way
    /// through - and a crossing bound somewhere the desktop no longer agrees
    /// with is not one this round may continue.
    pub(in crate::shell) fn continuing_crossing(&self, view_id: ViewId) -> Option<&str> {
        let crossing = self
            .views
            .iter()
            .find(|view| view.id() == view_id)?
            .motion
            .as_ref()?
            .outputs()
            .crossing_to()?;
        (self.desktop.output_name_for_view(view_id) == Some(crossing)).then_some(crossing)
    }

    /// Resumes every motion left held by a capture that installed no round.
    ///
    /// A capture freezes the live motions so the round it is about to install
    /// can take them over, but it runs before the action is known to change
    /// anything. An action the desktop rejects - a directional move at the
    /// edge of its layout, a resize already at its limit - leaves them frozen
    /// with no owner, no frame to advance them, no timeout and nothing for the
    /// settled audit to observe, so the desktop stays on the sample they were
    /// frozen at until some later action happens to capture again.
    ///
    /// Only an ownerless hold qualifies. An active round owns what it froze,
    /// and a queued one will replace it when it starts.
    pub(in crate::shell) fn resume_ownerless_motions(&mut self) -> bool {
        let mut resumed = false;
        for view in &mut self.views {
            if let Some(motion) = view.motion.as_mut() {
                resumed |= motion.resume();
            }
        }
        resumed
    }
}

/// Whole-object transform math shared by every transition that scales, slides
/// or fades a complete window.
///
/// This lived in the opening module, which meant the visibility fade, the
/// special-workspace transition and hit testing all depended on one feature's
/// module for shared geometry. It belongs beside the shared machine instead.
pub(in crate::shell) fn whole_object_scale(
    spec: sweets_config::WindowAnimationSpec,
    visibility: f64,
) -> f64 {
    if spec.effect() != sweets_config::WindowAnimationType::Zoom {
        return 1.0;
    }
    let visibility = visibility.clamp(0.0, 1.0);
    let hidden = spec.scale().value();
    (hidden + (1.0 - hidden) * visibility).clamp(hidden, 1.0)
}

/// The offset for one visibility sample
///
/// `direction` and `distance` are the spec's policies already resolved against
/// the object's own position, because `auto` is a derivation only the
/// compositor can make and a measured distance may legitimately exceed what a
/// configuration may write
pub(in crate::shell) fn whole_object_offset(
    spec: sweets_config::WindowAnimationSpec,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    visibility: f64,
) -> (i32, i32) {
    if spec.effect() != sweets_config::WindowAnimationType::Slide {
        return (0, 0);
    }
    interpolate_offset(direction.offset(distance), 1.0 - visibility.clamp(0.0, 1.0))
}

pub(in crate::shell) fn whole_object_endpoint_offset(
    spec: sweets_config::WindowAnimationSpec,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
) -> (i32, i32) {
    if spec.effect() == sweets_config::WindowAnimationType::Slide {
        direction.offset(distance)
    } else {
        (0, 0)
    }
}

/// The four edges an object lies along, as one mask
///
/// A layer surface reads them from its anchor and a window from its slot, but
/// the rule that turns them into a direction is the same one and is written
/// once, in [`edge_direction`]
pub(in crate::shell) mod edges {
    pub(in crate::shell) const TOP: u8 = 1;
    pub(in crate::shell) const BOTTOM: u8 = 2;
    pub(in crate::shell) const LEFT: u8 = 4;
    pub(in crate::shell) const RIGHT: u8 = 8;
    pub(in crate::shell) const HORIZONTAL: u8 = LEFT | RIGHT;
    pub(in crate::shell) const VERTICAL: u8 = TOP | BOTTOM;
}

/// The edge these put an object against, if they put it against one
///
/// One edge, or that edge plus both edges perpendicular to it, is the edge:
/// both describe an object lying along it. A corner names two rather than one,
/// and the tie is broken by policy rather than by measurement - the horizontal
/// edge wins - because a stack grows away from the horizontal edge it shares,
/// so asking which edge the object sits *closer* to would send the second entry
/// in a notification stack in from a different edge than the first
///
/// Everything left names no edge at all: all four, none, or two opposite ones,
/// where the object spans its area and lies along neither
pub(in crate::shell) const fn edge_direction(
    against: u8,
) -> Option<sweets_config::WindowAnimationDirection> {
    use sweets_config::WindowAnimationDirection as Direction;
    match against {
        edges::TOP => Some(Direction::Up),
        edges::BOTTOM => Some(Direction::Down),
        edges::LEFT => Some(Direction::Left),
        edges::RIGHT => Some(Direction::Right),
        value if value == edges::TOP | edges::HORIZONTAL => Some(Direction::Up),
        value if value == edges::BOTTOM | edges::HORIZONTAL => Some(Direction::Down),
        value if value == edges::LEFT | edges::VERTICAL => Some(Direction::Left),
        value if value == edges::RIGHT | edges::VERTICAL => Some(Direction::Right),
        value if value == edges::TOP | edges::LEFT || value == edges::BOTTOM | edges::LEFT => {
            Some(Direction::Left)
        }
        value if value == edges::TOP | edges::RIGHT || value == edges::BOTTOM | edges::RIGHT => {
            Some(Direction::Right)
        }
        _ => None,
    }
}

pub(in crate::shell) fn slot_direction(
    slot: LayoutRect,
    work_area: LayoutRect,
) -> Option<sweets_config::WindowAnimationDirection> {
    const SHARE: i32 = 8;
    let (slot_left, slot_top) = slot.location;
    let (area_left, area_top) = work_area.location;
    let horizontal = work_area.size.0 / SHARE;
    let vertical = work_area.size.1 / SHARE;
    let bottom_clearance = area_top
        .saturating_add(work_area.size.1)
        .saturating_sub(slot_top.saturating_add(slot.size.1));
    let right_clearance = area_left
        .saturating_add(work_area.size.0)
        .saturating_sub(slot_left.saturating_add(slot.size.0));
    let mut against = 0;
    if slot_top.saturating_sub(area_top) <= vertical {
        against |= edges::TOP;
    }
    if bottom_clearance <= vertical {
        against |= edges::BOTTOM;
    }
    if slot_left.saturating_sub(area_left) <= horizontal {
        against |= edges::LEFT;
    }
    if right_clearance <= horizontal {
        against |= edges::RIGHT;
    }
    edge_direction(against)
}

/// How far `object` must travel along `direction` to leave `output` entirely
///
/// This is what `distance = "auto"` measures, for a layer surface and a window
/// alike: the far edge of the object's own rectangle to the near edge of the
/// output it is pacing on. An object already outside the edge it travels toward
/// needs no travel at all, which a negative value is exactly saying
pub(in crate::shell) fn slide_clearing(
    object: LayoutRect,
    output: LayoutRect,
    direction: sweets_config::WindowAnimationDirection,
) -> sweets_config::WindowAnimationDistance {
    let (left, top) = object.location;
    let right = left.saturating_add(object.size.0);
    let bottom = top.saturating_add(object.size.1);
    let (output_left, output_top) = output.location;
    let output_right = output_left.saturating_add(output.size.0);
    let output_bottom = output_top.saturating_add(output.size.1);
    let travel = match direction {
        sweets_config::WindowAnimationDirection::Up => bottom.saturating_sub(output_top),
        sweets_config::WindowAnimationDirection::Down => output_bottom.saturating_sub(top),
        sweets_config::WindowAnimationDirection::Left => right.saturating_sub(output_left),
        sweets_config::WindowAnimationDirection::Right => output_right.saturating_sub(left),
    };
    sweets_config::WindowAnimationDistance::resolved(travel.max(0).unsigned_abs())
}

pub(in crate::shell) fn transform_layout_rect(
    rect: LayoutRect,
    anchor: LayoutRect,
    scale: f64,
    offset: (i32, i32),
) -> Option<LayoutRect> {
    let scaled = scale_layout_rect_about(rect, anchor, scale)?;
    Some(LayoutRect::new(
        (
            scaled.location.0.checked_add(offset.0)?,
            scaled.location.1.checked_add(offset.1)?,
        ),
        scaled.size,
    ))
}

pub(in crate::shell) fn transition_damage_bounds(
    outer: LayoutRect,
    endpoint_offset: (i32, i32),
    expansion: i32,
) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
    let endpoint = transform_layout_rect(outer, outer, 1.0, endpoint_offset).unwrap_or(outer);
    let left = outer.location.0.min(endpoint.location.0);
    let top = outer.location.1.min(endpoint.location.1);
    let right = outer
        .location
        .0
        .saturating_add(outer.size.0)
        .max(endpoint.location.0.saturating_add(endpoint.size.0));
    let bottom = outer
        .location
        .1
        .saturating_add(outer.size.1)
        .max(endpoint.location.1.saturating_add(endpoint.size.1));
    expanded(
        LayoutRect::new(
            (left, top),
            (right.saturating_sub(left), bottom.saturating_sub(top)),
        ),
        expansion,
    )
}

pub(in crate::shell) fn scale_layout_rect_about(
    rect: LayoutRect,
    anchor: LayoutRect,
    scale: f64,
) -> Option<LayoutRect> {
    if !scale.is_finite() || scale <= 0.0 || !positive(rect) || !positive(anchor) {
        return None;
    }
    let center = (
        f64::from(anchor.location.0) + f64::from(anchor.size.0) / 2.0,
        f64::from(anchor.location.1) + f64::from(anchor.size.1) / 2.0,
    );
    let start = (
        center.0 + (f64::from(rect.location.0) - center.0) * scale,
        center.1 + (f64::from(rect.location.1) - center.1) * scale,
    );
    let end = (
        center.0 + (f64::from(rect.location.0.saturating_add(rect.size.0)) - center.0) * scale,
        center.1 + (f64::from(rect.location.1.saturating_add(rect.size.1)) - center.1) * scale,
    );
    let [left, top, right, bottom] = [start.0, start.1, end.0, end.1].map(|value| {
        (value.is_finite() && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX))
            .then_some(value.round() as i32)
    });
    let (left, top, right, bottom) = (left?, top?, right?, bottom?);
    let width = right.checked_sub(left)?;
    let height = bottom.checked_sub(top)?;
    (width > 0 && height > 0).then_some(LayoutRect::new((left, top), (width, height)))
}

pub(in crate::shell) fn interpolate_offset(endpoint: (i32, i32), factor: f64) -> (i32, i32) {
    let factor = factor.clamp(0.0, 1.0);
    let interpolate = |value: i32| (f64::from(value) * factor).round() as i32;
    (interpolate(endpoint.0), interpolate(endpoint.1))
}

pub(in crate::shell) fn positive(rect: LayoutRect) -> bool {
    rect.size.0 > 0 && rect.size.1 > 0
}

pub(in crate::shell) fn expanded(
    rect: LayoutRect,
    amount: i32,
) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
    smithay::utils::Rectangle::new(
        (
            rect.location.0.saturating_sub(amount),
            rect.location.1.saturating_sub(amount),
        )
            .into(),
        (
            rect.size.0.saturating_add(amount.saturating_mul(2)),
            rect.size.1.saturating_add(amount.saturating_mul(2)),
        )
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        MotionAccept, MotionCore, MotionOutputs, MotionPhase, scale_layout_rect_about,
        transition_damage_bounds,
    };
    use crate::layout::LayoutRect;
    use std::time::Duration;

    /// A capture freezes every live motion for the round it is about to
    /// install. An action the desktop rejects installs none, and a held motion
    /// opens no frame, so nothing else would ever start it again: the desktop
    /// stays on the sample it was frozen at until some later action captures.
    #[test]
    fn an_unclaimed_hold_returns_to_its_own_clock() {
        let started = |at: Duration| {
            let mut core = MotionCore::new(
                crate::animation::TransitionGeneration::FIRST,
                "DP-1".to_owned(),
                sweets_config::AnimationSpec::default(),
            );
            let frame = core.frame(at);
            assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
            core
        };
        let mut core = started(Duration::ZERO);
        assert!(core.begin_sample(Duration::from_millis(50)).is_some());

        core.hold();
        assert!(core.begin_sample(Duration::from_millis(60)).is_none());

        assert!(core.resume());
        assert!(!core.is_held());
        // The same clock, so a hold that lasted one action is invisible: the
        // next real frame lands where an unheld motion would have been. It is
        // a later frame because time does not repeat - `sampled_through`
        // rejects a sample at an instant already drawn, which is what stopped
        // two monitors predicting their own vblanks from walking one motion
        // backwards.
        let mut unheld = started(Duration::ZERO);
        assert!(unheld.begin_sample(Duration::from_millis(50)).is_some());
        assert_eq!(
            core.begin_sample(Duration::from_millis(70)),
            unheld.begin_sample(Duration::from_millis(70))
        );
        // Only a hold is released; a running motion is already its own owner.
        assert!(!core.resume());
    }

    /// Progress is a function of the sample time, so that time may never go
    /// backwards or repeat. Each output predicts its own next presentation
    /// independently, and on a 60 Hz monitor beside a 144 Hz one those
    /// predictions interleave: the sample time was measured running backwards
    /// by up to 6 ms dozens of times in a single cross-monitor move, which
    /// walks the window backwards just as often.
    #[test]
    fn a_motion_never_samples_an_instant_it_has_already_drawn() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        assert!(core.begin_sample(Duration::from_millis(50)).is_some());
        // The other monitor's prediction lands earlier, and is refused.
        assert!(core.begin_sample(Duration::from_millis(44)).is_none());
        // So is the same instant offered twice.
        assert!(core.begin_sample(Duration::from_millis(50)).is_none());
        // Only a later one advances it.
        assert!(core.begin_sample(Duration::from_millis(51)).is_some());
    }

    /// One output clock advances a crossing motion at a time. The clock follows
    /// strict majority occupancy and stays put on a tie, keeping one coherent
    /// sample through the seam on mixed-refresh monitor pairs.
    #[test]
    fn crossing_motion_clock_follows_occupancy_and_retains_ties() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "HL-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        core.set_outputs(MotionOutputs::Crossing("HL-2".to_owned()));
        assert!(core.paced_by("HL-1"));

        core.update_pacing_output(40, 60);
        assert!(core.paced_by("HL-2"));
        core.update_pacing_output(50, 50);
        assert!(core.paced_by("HL-2"));

        core.update_pacing_output(60, 40);
        assert!(core.paced_by("HL-1"));
        core.update_pacing_output(0, 0);
        assert!(core.paced_by("HL-1"));
    }

    /// Every per-output question about a motion - pacing, preparing its
    /// sample, accepting its frame, inhibiting scanout - is one question, and
    /// it is about where the motion is drawn rather than where it started.
    /// Asking where it started left the monitor a window was arriving at
    /// unpaced, so it redrew only when something else damaged it and the
    /// travel arrived in a few large steps.
    #[test]
    fn a_crossing_motion_is_drawn_on_both_of_its_outputs() {
        let crossing = MotionOutputs::Crossing("HL-2".to_owned());
        assert!(crossing.draw_on("HL-1", "HL-1"));
        assert!(crossing.draw_on("HL-1", "HL-2"));
        assert!(!crossing.draw_on("HL-1", "HL-3"));
        assert!(!crossing.is_confined());

        // An ordinary layout motion is display-owned by the output pacing it.
        assert!(MotionOutputs::Confined.draw_on("HL-1", "HL-1"));
        assert!(!MotionOutputs::Confined.draw_on("HL-1", "HL-2"));

        // A drag residual names no destination, so it paces the output it
        // started on and the drag itself drives the rest.
        assert!(MotionOutputs::Unconfined.draw_on("HL-1", "HL-1"));
        assert!(!MotionOutputs::Unconfined.draw_on("HL-1", "HL-2"));
    }

    #[test]
    fn a_held_motion_neither_samples_nor_accepts() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        core.hold();
        assert!(core.is_held());
        // Holding freezes the accepted sample: no new frame is opened, and a
        // frame prepared before the hold cannot advance the timeline.
        assert!(core.begin_sample(Duration::from_millis(10)).is_none());
        let frame = core.frame(Duration::from_millis(10));
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Rejected);
    }

    #[test]
    fn the_first_accepted_frame_starts_the_timeline() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        assert!(core.is_source_phase());
        let (progress, endpoint) = core.begin_sample(Duration::ZERO).expect("source samples");
        assert!((progress - 0.0).abs() < f64::EPSILON);
        assert!(!endpoint);
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        assert!(matches!(core.phase, MotionPhase::Running(_)));
    }

    #[test]
    fn a_superseded_generation_is_rejected() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        let stale = crate::animation::AnimationFrameSample::new(
            crate::animation::TransitionGeneration::FIRST.next(),
            Duration::ZERO,
        );
        assert_eq!(core.accept_frame(stale, true), MotionAccept::Rejected);
    }

    #[test]
    fn uniform_projection_keeps_content_and_outer_on_one_center() {
        let outer = LayoutRect::new((10, 20), (100, 80));
        let content = LayoutRect::new((12, 22), (96, 76));
        assert_eq!(
            scale_layout_rect_about(content, outer, 0.8),
            Some(LayoutRect::new((22, 30), (76, 60)))
        );
        assert_eq!(scale_layout_rect_about(outer, outer, 1.0), Some(outer));
        assert!(scale_layout_rect_about(outer, outer, f64::NAN).is_none());
        assert!(scale_layout_rect_about(outer, outer, 0.0).is_none());
    }

    #[test]
    fn slide_damage_covers_the_complete_swept_extent() {
        assert_eq!(
            transition_damage_bounds(LayoutRect::new((10, 20), (100, 80)), (-48, 0), 8),
            smithay::utils::Rectangle::new((-46, 12).into(), (164, 96).into())
        );
    }

    /// The slot rule has four distinct answers over a two-dimensional space,
    /// and each layout reaches a different one. Getting it wrong is invisible
    /// in a settled frame - the window simply enters from the wrong edge - so
    /// the table is pinned rather than left to the harness
    #[test]
    fn a_slot_derives_the_work_area_edge_it_lies_along() {
        use sweets_config::WindowAnimationDirection as Direction;
        let area = LayoutRect::new((0, 0), (2560, 1440));
        let gap = 8;
        let half = 1280 - gap;
        let derive = |slot| super::slot_direction(slot, area);

        // Tile, master left, three windows: the master lies along the left and
        // both stack members along the right, so the stack enters as one
        let master = LayoutRect::new((gap, gap), (half, 1440 - 2 * gap));
        assert_eq!(derive(master), Some(Direction::Left));
        let stack_top = LayoutRect::new((1280 + gap, gap), (half, 720 - 2 * gap));
        let stack_bottom = LayoutRect::new((1280 + gap, 720 + gap), (half, 720 - 2 * gap));
        assert_eq!(derive(stack_top), Some(Direction::Right));
        assert_eq!(derive(stack_bottom), Some(Direction::Right));

        // A corner names two edges and the horizontal one wins, which is what
        // gives a 2x2 grid a side per column rather than a direction per cell
        let quarter = LayoutRect::new((gap, gap), (half, 720 - 2 * gap));
        assert_eq!(derive(quarter), Some(Direction::Left));

        // Master on top: one edge plus both perpendicular ones is still that
        // edge, and the stack below it derives the opposite
        let top = LayoutRect::new((gap, gap), (2560 - 2 * gap, 720 - gap));
        assert_eq!(derive(top), Some(Direction::Up));
        let bottom = LayoutRect::new((gap, 720 + gap), (2560 - 2 * gap, 720 - gap));
        assert_eq!(derive(bottom), Some(Direction::Down));

        // A single window lies along all four, and a centred column along two
        // opposite ones. Neither names an edge, so both fall back
        let whole = LayoutRect::new((gap, gap), (2560 - 2 * gap, 1440 - 2 * gap));
        assert_eq!(derive(whole), None);
        let centred = LayoutRect::new((854, gap), (852, 1440 - 2 * gap));
        assert_eq!(derive(centred), None);
    }

    /// A window changing size by a few pixels must not change which edge it
    /// enters from, which is the whole reason the rule is structural rather
    /// than a nearest-edge measurement
    #[test]
    fn a_slot_edge_is_stable_under_small_size_changes() {
        use sweets_config::WindowAnimationDirection as Direction;
        let area = LayoutRect::new((0, 0), (2560, 1440));
        for drift in [-6, -2, 0, 2, 6] {
            let master = LayoutRect::new((8, 8), (1272 + drift, 1424));
            assert_eq!(
                super::slot_direction(master, area),
                Some(Direction::Left),
                "master drifted by {drift}"
            );
        }
    }
}
