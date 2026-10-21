use std::time::Duration;

use crate::animation::Timeline;

pub(super) enum Clock {
    Timed(Option<Timeline>),
    Driven(f64),
    Immediate,
}

impl Clock {
    pub(super) fn new(position: Option<f64>) -> Self {
        position.map_or(Self::Timed(None), Self::Driven)
    }

    pub(super) fn sample(&self, at: Duration) -> (f64, bool) {
        match self {
            Self::Timed(timeline) => timeline.map_or((0.0, false), |timeline| {
                (timeline.bounded_progress(at), timeline.is_done(at))
            }),
            Self::Driven(position) => (*position, false),
            Self::Immediate => (1.0, true),
        }
    }

    pub(super) fn accept(&mut self, at: Duration, spec: sweets_config::AnimationSpec) {
        if let Self::Timed(timeline @ None) = self {
            *timeline = Timeline::from_config(true, 0.0, 1.0, at, spec)
                .ok()
                .flatten();
        }
    }

    pub(super) fn driven(&self) -> Option<f64> {
        match self {
            Self::Driven(position) => Some(*position),
            Self::Timed(_) | Self::Immediate => None,
        }
    }

    pub(super) fn drive(&mut self, position: f64) -> bool {
        let Self::Driven(current) = self else {
            return false;
        };
        let position = position.clamp(0.0, 1.0);
        let changed = *current != position;
        *current = position;
        changed
    }
}
