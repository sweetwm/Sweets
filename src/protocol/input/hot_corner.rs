use std::time::{Duration, Instant};

use smithay::utils::{Logical, Point};
use sweets_config::{BindingAction, Corner, HotCornerConfig, MonitorIdentity, MonitorSelector};

use super::State;
use crate::input::dispatched_from_binding;

#[derive(Clone, Copy, Debug)]
struct Zone {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Zone {
    fn contains(self, point: Point<f64, Logical>) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }
}

struct EffectiveCorner {
    zone: Zone,
    action: BindingAction,
    fullscreen: bool,
    delay: Duration,
}

struct EffectiveOutput {
    bounds: Zone,
    corners: [Option<EffectiveCorner>; 4],
}

pub(super) struct HotCornerOutput {
    pub name: String,
    pub make: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub powered: bool,
}

pub(in crate::protocol) struct HotCornerState {
    config: HotCornerConfig,
    outputs: Vec<EffectiveOutput>,
    occupied: Option<(usize, usize)>,
    deadline: Option<Instant>,
}

impl HotCornerState {
    pub(in crate::protocol) fn new(config: HotCornerConfig) -> Self {
        Self {
            config,
            outputs: Vec::new(),
            occupied: None,
            deadline: None,
        }
    }

    fn has_declarations(&self) -> bool {
        !self.config.declarations().is_empty()
    }

    fn replace_config(&mut self, config: HotCornerConfig) {
        self.config = config;
    }

    fn rebuild(&mut self, outputs: &[HotCornerOutput], pointer: Point<f64, Logical>) {
        self.outputs.clear();
        if self.config.declarations().is_empty() {
            self.seed(pointer);
            return;
        }
        for output in outputs
            .iter()
            .filter(|output| output.powered && output.width > 0 && output.height > 0)
        {
            let bounds = Zone {
                left: f64::from(output.x),
                top: f64::from(output.y),
                right: f64::from(output.x) + f64::from(output.width),
                bottom: f64::from(output.y) + f64::from(output.height),
            };
            let identity = MonitorIdentity {
                connector: &output.name,
                make: output.make.as_deref(),
                model: output.model.as_deref(),
                serial: output.serial.as_deref(),
            };
            let corners = std::array::from_fn(|index| {
                let corner = Corner::ALL[index];
                let chosen = self
                    .config
                    .declarations()
                    .iter()
                    .filter(|rule| {
                        rule.corner() == corner
                            && rule
                                .monitor()
                                .is_none_or(|selector| selector.matches(&identity))
                    })
                    .enumerate()
                    .max_by_key(|(order, rule)| {
                        let rank = match rule.monitor() {
                            Some(MonitorSelector::Connector(_)) => 2,
                            Some(MonitorSelector::Description(_)) => 1,
                            Some(MonitorSelector::Fallback) => 0,
                            None => 0,
                        };
                        (rank, *order)
                    })
                    .map(|(_, rule)| rule)?;
                let size = f64::from(chosen.size());
                let (left, right) = match corner {
                    Corner::TopLeft | Corner::BottomLeft => {
                        (bounds.left, (bounds.left + size).min(bounds.right))
                    }
                    Corner::TopRight | Corner::BottomRight => {
                        ((bounds.right - size).max(bounds.left), bounds.right)
                    }
                };
                let (top, bottom) = match corner {
                    Corner::TopLeft | Corner::TopRight => {
                        (bounds.top, (bounds.top + size).min(bounds.bottom))
                    }
                    Corner::BottomLeft | Corner::BottomRight => {
                        ((bounds.bottom - size).max(bounds.top), bounds.bottom)
                    }
                };
                Some(EffectiveCorner {
                    zone: Zone {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    action: chosen.action().clone(),
                    fullscreen: chosen.fullscreen(),
                    delay: chosen.delay(),
                })
            });
            if corners.iter().all(Option::is_none) {
                continue;
            }
            self.outputs.push(EffectiveOutput { bounds, corners });
        }
        self.seed(pointer);
    }

    fn occupancy(&self, point: Point<f64, Logical>) -> Option<(usize, usize)> {
        let (output_index, output) = self
            .outputs
            .iter()
            .enumerate()
            .find(|(_, output)| output.bounds.contains(point))?;
        output
            .corners
            .iter()
            .enumerate()
            .find(|(_, corner)| {
                corner
                    .as_ref()
                    .is_some_and(|corner| corner.zone.contains(point))
            })
            .map(|(corner_index, _)| (output_index, corner_index))
    }

    fn seed(&mut self, point: Point<f64, Logical>) {
        self.cancel_dwell();
        self.occupied = self.occupancy(point);
    }

    fn cancel_dwell(&mut self) {
        if self.deadline.take().is_some() {
            tracing::debug!("cancelled hot corner dwell");
        }
    }

    fn occupied_corner(&self) -> Option<&EffectiveCorner> {
        let (output, corner) = self.occupied?;
        self.outputs.get(output)?.corners.get(corner)?.as_ref()
    }

    fn enter(&mut self, point: Point<f64, Logical>, physical: bool) -> Option<&EffectiveCorner> {
        if self.outputs.is_empty() {
            return None;
        }
        let next = self.occupancy(point);
        let previous = std::mem::replace(&mut self.occupied, next);
        if !physical || next != previous {
            self.cancel_dwell();
        }
        if !physical || next == previous {
            return None;
        }
        self.occupied_corner()
    }
}

impl State {
    pub(crate) fn rebuild_hot_corners(&mut self) {
        let mut outputs = Vec::new();
        if self.hot_corners.has_declarations() {
            for entry in &self.outputs {
                let properties = entry.output.physical_properties();
                let location = entry.output.current_location();
                let name = entry.output.name();
                outputs.push(HotCornerOutput {
                    powered: self.output_is_powered(&name),
                    name,
                    make: (!properties.make.is_empty()).then_some(properties.make),
                    model: (!properties.model.is_empty()).then_some(properties.model),
                    serial: (!properties.serial_number.is_empty())
                        .then_some(properties.serial_number),
                    x: location.x,
                    y: location.y,
                    width: entry.size.w,
                    height: entry.size.h,
                });
            }
        }
        self.hot_corners
            .rebuild(&outputs, self.input.pointer_location);
    }

    pub(crate) fn replace_hot_corners(&mut self, config: &HotCornerConfig) {
        self.hot_corners.replace_config(config.clone());
        self.rebuild_hot_corners();
    }

    pub(crate) fn seed_hot_corners(&mut self) {
        self.hot_corners.seed(self.input.pointer_location);
    }

    pub(crate) fn handle_hot_corner_motion(&mut self, physical: bool) {
        let point = self.input.pointer_location;
        let Some(delay) = self
            .hot_corners
            .enter(point, physical)
            .map(|corner| corner.delay)
        else {
            return;
        };
        if !self.hot_corner_allowed() {
            tracing::debug!("hot corner entry refused by input policy");
            return;
        }
        if delay.is_zero() {
            self.queue_hot_corner_action();
        } else {
            self.hot_corners.deadline = Some(Instant::now() + delay);
            tracing::debug!(?delay, "armed hot corner dwell");
        }
    }

    fn hot_corner_allowed(&self) -> bool {
        let Some(corner) = self.hot_corners.occupied_corner() else {
            return false;
        };
        !self.is_session_locked()
            && !self.ipc_pick_active()
            && self.capture_authorized()
            && (if self.dnd.active {
                matches!(corner.action, BindingAction::ToggleOverview(_))
                    && self.overview_dnd_allowed()
            } else {
                !self.pointer.is_grabbed()
            })
            && (corner.fullscreen || !self.shell.fullscreen_at(self.input.pointer_location))
    }

    fn queue_hot_corner_action(&mut self) -> bool {
        let Some(dispatched) = self
            .hot_corners
            .occupied_corner()
            .and_then(|corner| dispatched_from_binding(&corner.action))
        else {
            tracing::debug!("hot corner action is unavailable");
            return false;
        };
        self.queue_action(dispatched);
        true
    }

    pub(crate) fn hot_corner_deadline(&self) -> Option<Instant> {
        self.hot_corners.deadline
    }

    pub(crate) fn refresh_hot_corner_dwell(&mut self) {
        if self.hot_corners.deadline.is_some()
            && (!self.hot_corner_allowed()
                || self.hot_corners.occupied
                    != self.hot_corners.occupancy(self.input.pointer_location))
        {
            self.cancel_hot_corner_dwell();
        }
    }

    pub(in crate::protocol) fn cancel_hot_corner_dwell(&mut self) {
        self.hot_corners.cancel_dwell();
    }

    pub(crate) fn finish_hot_corner_dwell(&mut self, now: Instant) -> bool {
        self.refresh_hot_corner_dwell();
        if self
            .hot_corners
            .deadline
            .is_none_or(|deadline| now < deadline)
        {
            return false;
        }
        self.hot_corners.deadline = None;
        self.queue_hot_corner_action()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use smithay::utils::Point;

    use super::{HotCornerOutput, HotCornerState};

    fn state(source: &str) -> HotCornerState {
        let config = sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("valid hot corner configuration");
        HotCornerState::new(config.hot_corners().clone())
    }

    fn output() -> HotCornerOutput {
        HotCornerOutput {
            name: "DP-1".into(),
            make: Some("DEL".into()),
            model: Some("P2720".into()),
            serial: None,
            x: 0,
            y: 0,
            width: 10,
            height: 10,
            powered: true,
        }
    }

    fn point(x: f64, y: f64) -> Point<f64, smithay::utils::Logical> {
        Point::from((x, y))
    }

    #[test]
    fn connector_beats_identity_and_generic_then_later_tie_wins() {
        let config = sweets_config::load_source(Path::new("/test/sweets.lua"), br#"
            sweets.hot_corner("top-left", "special_toggle", "generic")
            sweets.hot_corner("top-left", "special_toggle", "identity", { monitor = { make = "DEL" } })
            sweets.hot_corner("top-left", "special_toggle", "first", { monitor = "DP-1" })
            sweets.hot_corner("top-left", "special_toggle", "last", { monitor = "DP-1" })
        "#).expect("valid precedence declarations");
        let mut state = HotCornerState::new(config.hot_corners().clone());
        state.rebuild(&[output()], point(9.0, 9.0));
        let corner = state.enter(point(0.0, 0.0), true).expect("corner entry");
        assert_eq!(
            &corner.action,
            config.hot_corners().declarations()[3].action()
        );

        let mut other = output();
        other.name = "HDMI-A-1".into();
        state.rebuild(&[other], point(9.0, 9.0));
        let corner = state.enter(point(0.0, 0.0), true).expect("corner entry");
        assert_eq!(
            &corner.action,
            config.hot_corners().declarations()[1].action()
        );
    }

    #[test]
    fn overlap_order_and_fractional_half_open_edges() {
        let mut state = state(
            r#"
            sweets.hot_corner("top-left", "special_toggle", "left", { size = 8 })
            sweets.hot_corner("top-right", "special_toggle", "right", { size = 8 })
        "#,
        );
        state.rebuild(&[output()], point(9.0, 9.0));
        let left = state
            .enter(point(4.5, 0.5), true)
            .expect("left entry")
            .action
            .clone();
        state.enter(point(9.0, 9.0), true);
        let right = state.enter(point(8.0, 0.5), true).expect("right entry");
        assert_ne!(left, right.action);
        assert!(state.enter(point(10.0, 0.5), true).is_none());
        assert!(state.enter(point(9.999, 0.5), true).is_some());
    }

    #[test]
    fn refused_entry_and_rebuild_require_exit_before_next_fire() {
        let mut state = state(r#"sweets.hot_corner("top-left", "special_toggle", "notes")"#);
        state.rebuild(&[output()], point(0.5, 0.5));
        assert!(state.enter(point(0.6, 0.6), true).is_none());
        state.enter(point(9.0, 9.0), true);
        assert!(state.enter(point(0.5, 0.5), false).is_none());
        assert!(state.enter(point(0.6, 0.6), true).is_none());
        state.enter(point(9.0, 9.0), true);
        assert!(state.enter(point(0.5, 0.5), true).is_some());
        assert!(state.enter(point(0.6, 0.6), true).is_none());
        state.rebuild(&[output()], point(0.6, 0.6));
        assert!(state.enter(point(0.7, 0.7), true).is_none());
        let mut off = output();
        off.powered = false;
        state.rebuild(&[off], point(0.7, 0.7));
        assert!(state.enter(point(0.5, 0.5), true).is_none());
    }

    #[test]
    fn each_output_resolves_its_own_corner_and_crossing_rearms() {
        let config = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.hot_corner("top-left", "special_toggle", "generic")
                sweets.hot_corner("top-left", "special_toggle", "right", { monitor = "HDMI-A-1" })
            "#,
        )
        .expect("valid output declarations");
        let mut state = HotCornerState::new(config.hot_corners().clone());
        let mut right = output();
        right.name = "HDMI-A-1".into();
        right.x = 10;
        state.rebuild(&[output(), right], point(9.0, 9.0));
        let left = state
            .enter(point(0.5, 0.5), true)
            .expect("left output entry")
            .action
            .clone();
        let right = state
            .enter(point(10.5, 0.5), true)
            .expect("right output entry")
            .action
            .clone();
        assert_eq!(left, *config.hot_corners().declarations()[0].action());
        assert_eq!(right, *config.hot_corners().declarations()[1].action());
        assert!(state.enter(point(10.6, 0.6), true).is_none());
        assert!(state.enter(point(0.5, 0.5), true).is_some());
    }
}
