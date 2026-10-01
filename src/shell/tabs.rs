//! Group policy enters through the ordinary presentation transaction.
use super::{KeyboardFocusChange, ShellState};
use crate::desktop::{CycleDirection, DesktopState, Direction, TabSelection};

impl ShellState {
    pub(super) fn focus_change_is_visual(
        &self,
        change: impl FnOnce(&mut DesktopState) -> bool,
    ) -> bool {
        let mut proposed = self.desktop.clone();
        if !change(&mut proposed) {
            return false;
        }
        let before = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let after = proposed.stacking_top_to_bottom().collect::<Vec<_>>();
        before.len() != after.len()
            || after.iter().any(|id| !before.contains(id))
            || after
                .iter()
                .any(|id| proposed.target(*id) != self.desktop.target(*id))
    }

    fn change_group(&mut self, change: impl FnOnce(&mut DesktopState) -> bool) -> bool {
        self.capture_resize_presentation();
        if !change(&mut self.desktop) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }

    pub(crate) fn group_toggle(&mut self) -> bool {
        self.change_group(DesktopState::group_toggle)
    }
    pub(crate) fn group_leave(&mut self) -> bool {
        self.change_group(DesktopState::group_leave)
    }
    pub(crate) fn group_join(&mut self, direction: Direction) -> bool {
        self.change_group(|desktop| desktop.group_join(direction))
    }
    pub(crate) fn move_tab(&mut self, direction: CycleDirection) -> bool {
        self.change_group(|desktop| desktop.tab_move(direction))
    }

    pub(crate) fn select_tab(&mut self, selection: TabSelection) -> Option<KeyboardFocusChange> {
        let Some(id) = self.desktop.tab_target(selection) else {
            tracing::debug!(reason = "no matching tab", "tab action refused");
            return None;
        };
        let surface = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .root_surface()
            .clone();
        self.focus_toplevel(&surface)
    }
}

use super::{BorderFill, SceneBorder, SceneFillKind};
use crate::{
    desktop::{GroupId, TabBar, ViewId},
    layout::LayoutRect,
};
use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Logical, Rectangle},
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct TabVisuals(HashMap<(GroupId, ViewId), TabVisual>);

struct TabVisual {
    id: Id,
    commit: CommitCounter,
    fade: super::appearance::border::BorderFade,
    last: Option<TabParameters>,
}

#[derive(PartialEq)]
struct TabParameters {
    geometry: Rectangle<i32, Logical>,
    fill: BorderFill,
    radius: sweets_config::CornerRadius,
    clip: Option<Rectangle<i32, Logical>>,
    output_name: String,
    confined: bool,
    special: bool,
}

/// One sampled placement shared by drawing and pointer hit testing.
pub(super) struct TabPlacement {
    pub(super) outer: LayoutRect,
    pub(super) transform: Option<(LayoutRect, f64, (i32, i32), f32)>,
    pub(super) clip: Option<Rectangle<i32, Logical>>,
}

impl Default for TabVisual {
    fn default() -> Self {
        Self {
            id: Id::new(),
            commit: Default::default(),
            fade: Default::default(),
            last: None,
        }
    }
}

impl ShellState {
    pub(crate) fn replace_tabs_paints(&mut self, config: sweets_config::TabsConfig) {
        self.desktop.replace_tabs(config);
        self.replace_presented_tab_paints(config);
        self.forget_tab_fades();
    }

    pub(super) fn tab_under(
        &self,
        id: ViewId,
        frame: &super::appearance::window::WindowVisualFrame<'_>,
        point: smithay::utils::Point<f64, Logical>,
    ) -> Option<ViewId> {
        let bar = self.presented_tab_bar(id)?;
        let placement = self.tab_placement(id, frame);
        if placement
            .clip
            .is_some_and(|clip| !clip.to_f64().contains(point))
        {
            return None;
        }
        bar.members.iter().enumerate().find_map(|(index, member)| {
            let mut rect = tab_rectangle(&bar, placement.outer, index);
            if let Some((anchor, scale, offset, alpha)) = placement.transform {
                if alpha <= 0.0 {
                    return None;
                }
                rect =
                    super::transition::motion::transform_layout_rect(rect, anchor, scale, offset)?;
            }
            Rectangle::<i32, Logical>::new(rect.location.into(), rect.size.into())
                .to_f64()
                .contains(point)
                .then_some(*member)
        })
    }

    pub(super) fn tab_placement(
        &self,
        id: ViewId,
        frame: &super::appearance::window::WindowVisualFrame<'_>,
    ) -> TabPlacement {
        let mut placement = TabPlacement {
            outer: frame.geometry().outer(),
            transform: None,
            clip: frame.slide_clip(),
        };
        if let Some(sample) = self.resize_scene_sample(id) {
            placement.outer = sample.drawn.outer;
        } else if let Some(sample) = self.special_workspace_scene_sample(id) {
            placement.outer = sample.outer;
            placement.transform =
                Some((sample.outer, sample.scale, sample.offset, sample.visibility));
            placement.clip = frame.output_clip().map(|output| {
                let moved = Rectangle::new(
                    output.loc + smithay::utils::Point::from(sample.offset),
                    output.size,
                );
                output
                    .intersection(moved)
                    .unwrap_or_else(|| Rectangle::new(moved.loc, (0, 0).into()))
            });
        } else if let Some(sample) = self.open_fade_scene_sample(id) {
            placement.outer = sample.outer;
            placement.transform = Some((sample.outer, sample.scale, sample.offset, sample.fade));
        }
        placement
    }

    pub(crate) fn focus_tab(&mut self, id: ViewId) -> Option<KeyboardFocusChange> {
        if self.desktop.is_covering(self.desktop.focused()?) {
            return None;
        }
        let root = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .root_surface()
            .clone();
        self.focus_toplevel(&root)
    }

    pub(crate) fn wheel_tab(&self, member: ViewId, direction: CycleDirection) -> Option<ViewId> {
        self.desktop.tab_step(member, direction)
    }

    pub(super) fn capture_tab_elements(
        &mut self,
        view: ViewId,
        output: &str,
        opening: &super::transition::open::OpenCloseHandoff,
    ) -> Vec<SceneBorder> {
        self.presented_tab_bar(view)
            .filter(|bar| bar.members.len() == 1)
            .map(|bar| {
                self.tab_elements(
                    &bar,
                    opening.outer,
                    output,
                    false,
                    self.presented_is_special(view),
                    None,
                    Some((opening.anchor, opening.scale, opening.offset, opening.alpha)),
                )
            })
            .unwrap_or_default()
    }

    pub(super) fn outgoing_tab_elements(
        &self,
        presentation: &super::OutgoingPresentation,
    ) -> Vec<super::SceneElement> {
        let sample = presentation.scene_sample();
        let commit = presentation.damage().map(|damage| damage.commit);
        presentation
            .tabs
            .iter()
            .cloned()
            .map(|mut tab| {
                tab.fill = tab.fill.scaled(sample.alpha);
                super::hit_test::project_window_shadow(
                    &mut tab,
                    sample.outer,
                    sample.scale,
                    sample.offset,
                );
                if let Some(commit) = commit {
                    tab.commit = commit;
                }
                super::SceneElement::Border(tab)
            })
            .collect()
    }

    pub(super) fn tab_fades_live(&self) -> bool {
        self.tab_visuals
            .0
            .values()
            .any(|visual| visual.fade.is_live())
    }
    pub(super) fn settle_tab_fades(&mut self) -> bool {
        self.tab_visuals
            .0
            .values_mut()
            .fold(false, |changed, visual| changed | visual.fade.settle())
    }
    pub(super) fn forget_tab_fades(&mut self) {
        for visual in self.tab_visuals.0.values_mut() {
            visual.fade.forget();
        }
    }

    pub(super) fn prepare_tab_frame(&mut self, sampled_at: std::time::Duration) -> bool {
        let focus = self.visually_focused_view();
        let bars = self
            .visual_presentation_order()
            .into_iter()
            .filter_map(|id| self.presented_tab_bar(id))
            .collect::<Vec<_>>();
        let keys = bars
            .iter()
            .flat_map(|bar| bar.members.iter().map(|member| (bar.group, *member)))
            .collect::<Vec<_>>();
        self.tab_visuals.0.retain(|key, _| keys.contains(key));
        let mut live = false;
        for bar in bars {
            for member in &bar.members {
                let paint = tab_paint(&bar, *member, focus, self.desktop.is_urgent(*member));
                live |= self
                    .tab_visuals
                    .0
                    .entry((bar.group, *member))
                    .or_default()
                    .fade
                    .prepare(
                        BorderFill::from_config(paint),
                        sampled_at,
                        self.animations.enabled(),
                        self.animations.border(),
                    );
            }
        }
        live
    }

    /// Chrome is separate from the window image and uses the drawn outer sample.
    #[expect(
        clippy::too_many_arguments,
        reason = "chrome shares its owner's complete scene placement"
    )]
    pub(super) fn tab_elements(
        &mut self,
        bar: &TabBar,
        outer: LayoutRect,
        output: &str,
        confined: bool,
        special: bool,
        clip: Option<Rectangle<i32, Logical>>,
        transform: Option<(LayoutRect, f64, (i32, i32), f32)>,
    ) -> Vec<SceneBorder> {
        let focus = self.visually_focused_view();
        let count = bar.members.len();
        if count == 0 {
            return Vec::new();
        }
        let mut borders = Vec::with_capacity(count);
        for (index, member) in bar.members.iter().enumerate() {
            let geometry = tab_rectangle(bar, outer, index);
            let paint = tab_paint(bar, *member, focus, self.desktop.is_urgent(*member));
            let visual = self.tab_visuals.0.entry((bar.group, *member)).or_default();
            let rect = Rectangle::new(geometry.location.into(), geometry.size.into());
            let mut border = SceneBorder {
                id: visual.id.clone(),
                commit: visual.commit,
                kind: SceneFillKind::Whole,
                fill: visual.fade.fill(BorderFill::from_config(paint)),
                geometry: rect,
                shape: rect,
                content: rect,
                content_radius: sweets_config::CornerRadius::uniform(bar.config.corner_radius()),
                width: 0,
                primary: false,
                output_name: output.to_owned(),
                exclusive_output: confined,
                snapshot_owner: None,
                special,
                clip,
            };
            if let Some((anchor, scale, offset, alpha)) = transform {
                super::hit_test::project_window_shadow(&mut border, anchor, scale, offset);
                border.fill = border.fill.scaled(alpha);
            }
            let parameters = TabParameters {
                geometry: border.geometry,
                fill: border.fill,
                radius: border.content_radius,
                clip,
                output_name: output.to_owned(),
                confined,
                special,
            };
            if visual.last.as_ref() != Some(&parameters) {
                visual.commit.increment();
                visual.last = Some(parameters);
            }
            border.commit = visual.commit;
            borders.push(border);
        }
        borders
    }
}

fn tab_paint(
    bar: &TabBar,
    member: ViewId,
    focused: Option<ViewId>,
    urgent: bool,
) -> sweets_config::BorderPaint {
    if member == bar.shown {
        if focused == Some(bar.shown) {
            bar.config.focused()
        } else {
            bar.config.active()
        }
    } else if urgent {
        bar.config.urgent()
    } else {
        bar.config.inactive()
    }
}

fn tab_rectangle(bar: &TabBar, outer: LayoutRect, index: usize) -> LayoutRect {
    // Each shared logical edge is identical on both adjacent segments, so the
    // renderer rounds that one edge identically on every output scale.
    let width = i64::from(outer.size.0.max(0));
    let count = bar.members.len().max(1) as i64;
    let left = (width * index as i64 / count) as i32;
    let right = (width * (index + 1) as i64 / count) as i32;
    LayoutRect::new(
        (
            outer.location.0 + left,
            outer.location.1 - i32::from(bar.height) - i32::from(bar.gap),
        ),
        (right - left, i32::from(bar.height)),
    )
}
