//! one geometry motion per view.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::animation::{AnimationFrameSample, Timeline, TransitionGeneration};
use crate::desktop::ViewId;
use crate::layout::{LayoutRect, SlideTie};

#[derive(Clone, Copy, Debug)]
enum MotionPhase {
    Source,
    Running(Timeline),
    Held(Option<Timeline>),
}

/// the clock for one geometry transition. A coordinated batch owns one;
/// ownerless motion keeps its own.
pub(in crate::shell) struct MotionClock {
    generation: TransitionGeneration,
    spec: sweets_config::AnimationSpec,
    phase: MotionPhase,
    sampled_through: Option<Duration>,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct MotionSample {
    frame: AnimationFrameSample,
    progress: f64,
    endpoint: bool,
    source: bool,
}

enum MotionTiming {
    Owned(MotionClock),
    Shared,
}

/// what accepting one prepared frame did to the motion
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum MotionAccept {
    /// the sample belonged to a superseded generation, or none was pending
    Rejected,
    /// the timeline is now running, or continues to run
    Running,
    /// the motion reached its target and should be retired
    Endpoint,
}

/// identity, output ownership and damage bookkeeping for one participant.
/// Only ownerless motion carries timing here; a coordinated batch owns it.
pub(in crate::shell) struct MotionCore {
    generation: TransitionGeneration,
    output_name: String,
    timing: MotionTiming,
    damage_id: Id,
    damage_commit: CommitCounter,
    outputs: MotionOutputs,
    pacing_destination: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum MotionOutputs {
    /// only the output pacing it, so curve overshoot cannot enter a neighbour
    #[default]
    Confined,
    Crossing(String),
    Unconfined,
}

impl MotionOutputs {
    /// true while the motion may only be drawn on the output pacing it
    pub(crate) const fn is_confined(&self) -> bool {
        matches!(self, Self::Confined)
    }

    pub(crate) fn draw_on(&self, source: &str, output_name: &str) -> bool {
        source == output_name || self.crossing_to() == Some(output_name)
    }

    /// the output a crossing motion is travelling to.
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
            timing: MotionTiming::Owned(MotionClock::new(generation, spec)),
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
            outputs: MotionOutputs::Confined,
            pacing_destination: false,
        }
    }

    pub(in crate::shell) fn participant(
        generation: TransitionGeneration,
        output_name: String,
    ) -> Self {
        Self {
            generation,
            output_name,
            timing: MotionTiming::Shared,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
            outputs: MotionOutputs::Confined,
            pacing_destination: false,
        }
    }

    pub(in crate::shell) const fn is_coordinated_relayout(&self) -> bool {
        matches!(self.timing, MotionTiming::Shared)
    }

    pub(in crate::shell) fn set_outputs(&mut self, outputs: MotionOutputs) {
        self.outputs = outputs;
    }

    pub(in crate::shell) fn outputs(&self) -> &MotionOutputs {
        &self.outputs
    }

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

    /// true when `output_name` supplies this motion's presentation timestamp
    pub(in crate::shell) fn paced_by(&self, output_name: &str) -> bool {
        self.pacing_output() == output_name
    }

    pub(in crate::shell) fn pacing_output(&self) -> &str {
        if self.pacing_destination
            && let Some(destination) = self.outputs.crossing_to()
        {
            destination
        } else {
            &self.output_name
        }
    }

    /// true while this motion may only be drawn on [`Self::output_name`]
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
        match &self.timing {
            MotionTiming::Owned(clock) => clock.is_source_phase(),
            MotionTiming::Shared => false,
        }
    }

    pub(in crate::shell) const fn is_held(&self) -> bool {
        match &self.timing {
            MotionTiming::Owned(clock) => clock.is_held(),
            MotionTiming::Shared => false,
        }
    }

    pub(in crate::shell) fn hold(&mut self) {
        if let MotionTiming::Owned(clock) = &mut self.timing {
            clock.hold();
        }
    }

    pub(in crate::shell) fn resume(&mut self) -> bool {
        match &mut self.timing {
            MotionTiming::Owned(clock) => clock.resume(),
            MotionTiming::Shared => false,
        }
    }

    pub(in crate::shell) fn damage_id(&self) -> &Id {
        &self.damage_id
    }

    pub(in crate::shell) const fn damage_commit(&self) -> CommitCounter {
        self.damage_commit
    }

    /// samples full eased travel, each property decides its own bounds
    pub(in crate::shell) fn begin_unbounded_sample(
        &mut self,
        sampled_at: Duration,
    ) -> Option<(f64, bool)> {
        let MotionTiming::Owned(clock) = &mut self.timing else {
            return None;
        };
        let sample = clock.begin_sample(sampled_at)?;
        self.damage_commit.increment();
        Some((sample.progress, sample.endpoint))
    }

    /// accounts for an input-driven frame without starting or advancing a clock
    pub(in crate::shell) fn begin_external_sample(&mut self, sampled_at: Duration) -> bool {
        let MotionTiming::Owned(clock) = &mut self.timing else {
            return false;
        };
        if !clock.begin_external_sample(sampled_at) {
            return false;
        }
        self.damage_commit.increment();
        true
    }

    pub(in crate::shell) fn restart(&mut self) {
        if let MotionTiming::Owned(clock) = &mut self.timing {
            clock.restart();
        }
    }

    pub(in crate::shell) fn frame(&self, sampled_at: Duration) -> AnimationFrameSample {
        AnimationFrameSample::new(self.generation, sampled_at)
    }

    /// applies one prepared frame that the renderer accepted
    pub(in crate::shell) fn accept_frame(
        &mut self,
        frame: AnimationFrameSample,
        endpoint: bool,
    ) -> MotionAccept {
        match &mut self.timing {
            MotionTiming::Owned(clock) => clock.accept_frame(frame, endpoint),
            MotionTiming::Shared => MotionAccept::Rejected,
        }
    }

    pub(in crate::shell) fn prepare_shared(&mut self) {
        debug_assert!(self.is_coordinated_relayout());
        self.damage_commit.increment();
    }
}

impl MotionClock {
    pub(in crate::shell) const fn new(
        generation: TransitionGeneration,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            generation,
            spec,
            phase: MotionPhase::Source,
            sampled_through: None,
        }
    }

    pub(in crate::shell) const fn is_source_phase(&self) -> bool {
        matches!(self.phase, MotionPhase::Source)
    }

    pub(in crate::shell) const fn is_held(&self) -> bool {
        matches!(self.phase, MotionPhase::Held(_))
    }

    pub(in crate::shell) fn hold(&mut self) -> bool {
        let changed = !self.is_held();
        self.phase = MotionPhase::Held(match self.phase {
            MotionPhase::Running(timeline) => Some(timeline),
            MotionPhase::Source => None,
            MotionPhase::Held(timeline) => timeline,
        });
        changed
    }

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

    pub(in crate::shell) fn begin_sample(&mut self, sampled_at: Duration) -> Option<MotionSample> {
        if self
            .sampled_through
            .is_some_and(|through| sampled_at <= through)
        {
            return None;
        }
        let (progress, endpoint) = match self.phase {
            MotionPhase::Source => (0.0, false),
            MotionPhase::Running(timeline) => {
                (timeline.progress(sampled_at), timeline.is_done(sampled_at))
            }
            MotionPhase::Held(_) => return None,
        };
        self.sampled_through = Some(sampled_at);
        Some(MotionSample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            progress,
            endpoint,
            source: self.is_source_phase(),
        })
    }

    pub(in crate::shell) fn begin_external_sample(&mut self, sampled_at: Duration) -> bool {
        if self
            .sampled_through
            .is_some_and(|through| sampled_at <= through)
        {
            return false;
        }
        self.sampled_through = Some(sampled_at);
        true
    }

    pub(in crate::shell) fn restart(&mut self) {
        self.phase = MotionPhase::Source;
        self.sampled_through = None;
    }

    pub(in crate::shell) fn accept(&mut self, sample: MotionSample) -> MotionAccept {
        self.accept_frame(sample.frame, sample.endpoint)
    }

    fn accept_frame(&mut self, frame: AnimationFrameSample, endpoint: bool) -> MotionAccept {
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

impl MotionSample {
    /// Full eased travel; each consumer applies its own property bounds.
    pub(in crate::shell) const fn progress(self) -> f64 {
        self.progress
    }

    pub(in crate::shell) fn bounded_progress(self) -> f64 {
        self.progress.clamp(0.0, 1.0)
    }

    pub(in crate::shell) const fn is_source(self) -> bool {
        self.source
    }

    pub(in crate::shell) const fn is_endpoint(self) -> bool {
        self.endpoint
    }
}

pub(in crate::shell) enum GeometryMotion {
    Move(super::movement::WindowMovement),
    Resize(super::resize::WindowResize),
}

impl GeometryMotion {
    pub(in crate::shell) const fn is_coordinated_relayout(&self) -> bool {
        match self {
            Self::Move(movement) => movement.is_coordinated_relayout(),
            Self::Resize(_) => true,
        }
    }

    pub(in crate::shell) fn prepare_shared(&mut self, sample: MotionSample) -> bool {
        match self {
            Self::Move(movement) => movement.prepare_shared(sample),
            Self::Resize(resize) => {
                resize.prepare_shared(sample);
                true
            }
        }
    }

    pub(in crate::shell) fn has_pending_sample(&self) -> bool {
        match self {
            Self::Move(movement) => movement.has_pending_sample(),
            Self::Resize(resize) => resize.has_pending_sample(),
        }
    }

    pub(in crate::shell) fn accept_shared(&mut self, accepted: MotionAccept) -> bool {
        match self {
            Self::Move(movement) => movement.accept_shared(accepted),
            Self::Resize(resize) => resize.accept_shared(accepted),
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

    pub(in crate::shell) fn pacing_output(&self) -> &str {
        match self {
            Self::Move(movement) => movement.pacing_output(),
            Self::Resize(resize) => resize.pacing_output(),
        }
    }

    /// the output this motion is drawing on
    pub(in crate::shell) fn output_name(&self) -> &str {
        match self {
            Self::Move(movement) => movement.output_name(),
            Self::Resize(resize) => resize.output_name(),
        }
    }

    pub(in crate::shell) const fn exclusive_output(&self) -> bool {
        match self {
            Self::Move(movement) => movement.exclusive_output(),
            Self::Resize(resize) => resize.exclusive_output(),
        }
    }

    /// which outputs this motion owns while it runs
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

    pub(in crate::shell) fn accepted_presentation(&self) -> (LayoutRect, LayoutRect) {
        match self {
            Self::Move(movement) => movement.accepted_presentation(),
            Self::Resize(resize) => resize.accepted_presentation(),
        }
    }

    pub(in crate::shell) const fn target_presentation(&self) -> (LayoutRect, LayoutRect) {
        match self {
            Self::Move(movement) => movement.target_presentation(),
            Self::Resize(resize) => resize.target_presentation(),
        }
    }
}

impl crate::shell::ShellState {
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

    pub(in crate::shell) fn continuing_crossing(
        &self,
        view_id: ViewId,
        target_output: &str,
    ) -> Option<&str> {
        let crossing = self
            .views
            .iter()
            .find(|view| view.id() == view_id)?
            .motion
            .as_ref()?
            .outputs()
            .crossing_to()?;
        (crossing == target_output).then_some(crossing)
    }

    pub(in crate::shell) fn resume_ownerless_motions(&mut self) -> bool {
        let mut resumed = self.resume_window_relayout_clock();
        for view in &mut self.views {
            if let Some(movement) = view.motion.as_mut().and_then(GeometryMotion::as_move_mut) {
                resumed |= movement.resume();
            }
        }
        resumed
    }
}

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

/// the four edges an object lies along, as one mask
pub(in crate::shell) mod edges {
    pub(in crate::shell) const TOP: u8 = 1;
    pub(in crate::shell) const BOTTOM: u8 = 2;
    pub(in crate::shell) const LEFT: u8 = 4;
    pub(in crate::shell) const RIGHT: u8 = 8;
    pub(in crate::shell) const HORIZONTAL: u8 = LEFT | RIGHT;
    pub(in crate::shell) const VERTICAL: u8 = TOP | BOTTOM;
    pub(in crate::shell) const TOP_LEFT: u8 = TOP | LEFT;
    pub(in crate::shell) const TOP_RIGHT: u8 = TOP | RIGHT;
    pub(in crate::shell) const BOTTOM_LEFT: u8 = BOTTOM | LEFT;
    pub(in crate::shell) const BOTTOM_RIGHT: u8 = BOTTOM | RIGHT;
}

/// the edge these put an object against, if they put it against one
pub(in crate::shell) const fn edge_direction(
    against: u8,
    tie: SlideTie,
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
        edges::TOP_LEFT | edges::TOP_RIGHT | edges::BOTTOM_LEFT | edges::BOTTOM_RIGHT => {
            Some(corner_direction(against, tie))
        }
        _ => None,
    }
}

/// one corner resolved along `tie`
const fn corner_direction(against: u8, tie: SlideTie) -> sweets_config::WindowAnimationDirection {
    use sweets_config::WindowAnimationDirection as Direction;
    match tie {
        SlideTie::Horizontal => {
            if against & edges::LEFT != 0 {
                Direction::Left
            } else {
                Direction::Right
            }
        }
        SlideTie::Vertical => {
            if against & edges::TOP != 0 {
                Direction::Up
            } else {
                Direction::Down
            }
        }
    }
}

/// the work-area edge a layout slot lies along, if it lies along one
pub(in crate::shell) fn slot_direction(
    slot: LayoutRect,
    work_area: LayoutRect,
    tie: SlideTie,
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
    edge_direction(against, tie)
}

/// how far `object` must travel along `direction` to leave `output` entirely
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
        MotionAccept, MotionCore, MotionOutputs, scale_layout_rect_about, transition_damage_bounds,
    };
    use crate::layout::{LayoutRect, SlideTie};
    use std::time::Duration;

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
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(50))
                .is_some()
        );

        core.hold();
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(60))
                .is_none()
        );

        assert!(core.resume());
        assert!(!core.is_held());
        let mut unheld = started(Duration::ZERO);
        assert!(
            unheld
                .begin_unbounded_sample(Duration::from_millis(50))
                .is_some()
        );
        assert_eq!(
            core.begin_unbounded_sample(Duration::from_millis(70)),
            unheld.begin_unbounded_sample(Duration::from_millis(70))
        );
        // only a hold is released; a running motion is already its own owner.
        assert!(!core.resume());
    }

    #[test]
    fn a_motion_never_samples_an_instant_it_has_already_drawn() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(50))
                .is_some()
        );
        // the other monitor's prediction lands earlier, and is refused
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(44))
                .is_none()
        );
        // so is the same instant offered twice
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(50))
                .is_none()
        );
        // only a later one advances it
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(51))
                .is_some()
        );
    }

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

    #[test]
    fn a_crossing_motion_is_drawn_on_both_of_its_outputs() {
        let crossing = MotionOutputs::Crossing("HL-2".to_owned());
        assert!(crossing.draw_on("HL-1", "HL-1"));
        assert!(crossing.draw_on("HL-1", "HL-2"));
        assert!(!crossing.draw_on("HL-1", "HL-3"));
        assert!(!crossing.is_confined());

        assert!(MotionOutputs::Confined.draw_on("HL-1", "HL-1"));
        assert!(!MotionOutputs::Confined.draw_on("HL-1", "HL-2"));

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
        assert!(
            core.begin_unbounded_sample(Duration::from_millis(10))
                .is_none()
        );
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
        let (progress, endpoint) = core
            .begin_unbounded_sample(Duration::ZERO)
            .expect("source samples");
        assert!((progress - 0.0).abs() < f64::EPSILON);
        assert!(!endpoint);
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        assert!(!core.is_source_phase());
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

    #[test]
    fn a_slot_derives_the_work_area_edge_it_lies_along() {
        use sweets_config::WindowAnimationDirection as Direction;
        let area = LayoutRect::new((0, 0), (2560, 1440));
        let gap = 8;
        let half = 1280 - gap;
        let derive = |slot| super::slot_direction(slot, area, SlideTie::Horizontal);

        // tile, master left, two windows: neither is against a corner, so no
        // tie is involved and each takes the one edge it lies along
        let master = LayoutRect::new((gap, gap), (half, 1440 - 2 * gap));
        assert_eq!(derive(master), Some(Direction::Left));
        let column = LayoutRect::new((1280 + gap, gap), (half, 1440 - 2 * gap));
        assert_eq!(derive(column), Some(Direction::Right));

        // a corner names two edges, and the horizontal tie takes the one that
        // gives a 2x2 grid a side per column rather than a direction per cell
        let quarter = LayoutRect::new((gap, gap), (half, 720 - 2 * gap));
        assert_eq!(derive(quarter), Some(Direction::Left));

        // master on top: one edge plus both perpendicular ones is still that
        // edge, and the stack below it derives the opposite
        let top = LayoutRect::new((gap, gap), (2560 - 2 * gap, 720 - gap));
        assert_eq!(derive(top), Some(Direction::Up));
        let bottom = LayoutRect::new((gap, 720 + gap), (2560 - 2 * gap, 720 - gap));
        assert_eq!(derive(bottom), Some(Direction::Down));

        // a single window lies along all four, and a centred column along two
        // opposite ones. Neither names an edge, so both fall back
        let whole = LayoutRect::new((gap, gap), (2560 - 2 * gap, 1440 - 2 * gap));
        assert_eq!(derive(whole), None);
        let centred = LayoutRect::new((854, gap), (852, 1440 - 2 * gap));
        assert_eq!(derive(centred), None);
    }

    #[test]
    fn a_stack_member_enters_along_the_axis_its_own_stack_grows() {
        use sweets_config::WindowAnimationDirection as Direction;
        let area = LayoutRect::new((0, 0), (2560, 1440));
        let gap = 8;
        let half = 1280 - gap;
        let stack_top = LayoutRect::new((1280 + gap, gap), (half, 720 - 2 * gap));
        let stack_bottom = LayoutRect::new((1280 + gap, 720 + gap), (half, 720 - 2 * gap));

        // master left: the stack axis is vertical, so each member takes the
        // horizontal edge of the work area it is nearest to along that axis
        let derive = |slot| super::slot_direction(slot, area, SlideTie::Vertical);
        assert_eq!(derive(stack_top), Some(Direction::Up));
        assert_eq!(derive(stack_bottom), Some(Direction::Down));

        // a middle member is against one edge only, so there is no tie to
        // break and it keeps the edge it actually lies along
        let middle = LayoutRect::new((1280 + gap, 480 + gap), (half, 480 - 2 * gap));
        assert_eq!(derive(middle), Some(Direction::Right));

        // master top: the stack axis is horizontal, which is what the fixed
        // tie already gave. This half of the table must not move
        let derive = |slot| super::slot_direction(slot, area, SlideTie::Horizontal);
        let stack_left = LayoutRect::new((gap, 720 + gap), (half, 720 - 2 * gap));
        let stack_right = LayoutRect::new((1280 + gap, 720 + gap), (half, 720 - 2 * gap));
        assert_eq!(derive(stack_left), Some(Direction::Left));
        assert_eq!(derive(stack_right), Some(Direction::Right));
    }

    #[test]
    fn a_slot_edge_is_stable_under_small_size_changes() {
        use sweets_config::WindowAnimationDirection as Direction;
        let area = LayoutRect::new((0, 0), (2560, 1440));
        for drift in [-6, -2, 0, 2, 6] {
            let master = LayoutRect::new((8, 8), (1272 + drift, 1424));
            assert_eq!(
                super::slot_direction(master, area, SlideTie::Horizontal),
                Some(Direction::Left),
                "master drifted by {drift}"
            );
        }
    }
}
