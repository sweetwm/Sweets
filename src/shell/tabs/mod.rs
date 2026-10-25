mod column;
mod geometry;
mod policy;
pub(crate) mod text;
use super::{KeyboardFocusChange, ShellState};
use crate::desktop::CycleDirection;

use super::{BorderFill, SceneBorder, SceneFillKind};
use crate::{
    desktop::{GroupId, TabBar, ViewId},
    layout::LayoutRect,
};
use geometry::{bar_rectangle, tab_rectangle};
use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Logical, Rectangle},
};
use std::collections::HashMap;

/// tab button or the neutral space within its bar
#[derive(Clone, Copy)]
pub(crate) enum TabHit {
    Member(ViewId),
    Gap { owner: ViewId },
}

impl TabHit {
    /// gaps consume bar input without selecting a member
    pub(crate) fn member(self) -> Option<ViewId> {
        match self {
            Self::Member(member) => Some(member),
            Self::Gap { .. } => None,
        }
    }

    /// member or bar owner used by drop targeting
    pub(crate) fn view(self) -> ViewId {
        match self {
            Self::Member(view) | Self::Gap { owner: view } => view,
        }
    }
}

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
        self.desktop.replace_tabs(config.clone());
        self.replace_presented_tab_paints(config);
        self.forget_tab_fades();
    }

    pub(super) fn tab_under(
        &self,
        id: ViewId,
        frame: &super::appearance::window::WindowVisualFrame<'_>,
        point: smithay::utils::Point<f64, Logical>,
    ) -> Option<TabHit> {
        let bar = self.presented_tab_bar(id)?;
        let placement = self.tab_placement(id, frame, &bar);
        if placement
            .clip
            .is_some_and(|clip| !clip.to_f64().contains(point))
        {
            return None;
        }
        let project = |mut rect: LayoutRect| {
            if let Some((anchor, scale, offset, alpha)) = placement.transform {
                if alpha <= 0.0 {
                    return None;
                }
                rect =
                    super::transition::motion::transform_layout_rect(rect, anchor, scale, offset)?;
            }
            Some(rect)
        };
        let bounds = project(bar_rectangle(&bar, placement.outer))?;
        if !Rectangle::<i32, Logical>::new(bounds.location.into(), bounds.size.into())
            .to_f64()
            .contains(point)
        {
            return None;
        }
        let member = bar.members.iter().enumerate().find_map(|(index, member)| {
            let rect = project(tab_rectangle(&bar, placement.outer, index))?;
            Rectangle::<i32, Logical>::new(rect.location.into(), rect.size.into())
                .to_f64()
                .contains(point)
                .then_some(*member)
        });
        Some(member.map_or(TabHit::Gap { owner: id }, TabHit::Member))
    }

    pub(in crate::shell) fn tab_press_region(&self, member: ViewId) -> Option<LayoutRect> {
        self.visual_presentation_order().into_iter().find_map(|id| {
            let bar = self.presented_tab_bar(id)?;
            if !bar.members.contains(&member) {
                return None;
            }
            let frame = self.window_visual_frame(id)?;
            let placement = self.tab_placement(id, &frame, &bar);
            let mut rect = bar_rectangle(&bar, placement.outer);
            if let Some((anchor, scale, offset, _)) = placement.transform {
                rect =
                    super::transition::motion::transform_layout_rect(rect, anchor, scale, offset)?;
            }
            if let Some(clip) = placement.clip {
                let clipped =
                    Rectangle::<i32, Logical>::new(rect.location.into(), rect.size.into())
                        .intersection(clip)?;
                rect = LayoutRect::new(clipped.loc.into(), clipped.size.into());
            }
            Some(rect)
        })
    }

    pub(super) fn tab_placement(
        &self,
        id: ViewId,
        frame: &super::appearance::window::WindowVisualFrame<'_>,
        bar: &TabBar,
    ) -> TabPlacement {
        let mut placement = TabPlacement {
            outer: frame.geometry().outer(),
            transform: None,
            clip: frame.slide_clip(),
        };
        if let Some(sample) = self.resize_scene_sample(id) {
            placement.outer = sample.drawn.outer;
            placement.transform = Some((sample.drawn.outer, 1.0, (0, 0), sample.tab_alpha));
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
        } else if bar.members.len() == 1
            && let Some(sample) = self.open_fade_scene_sample(id)
        {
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
    ) -> Vec<super::SceneElement> {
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
            .filter_map(|mut element| {
                match &mut element {
                    super::SceneElement::Border(tab) => {
                        tab.fill = tab.fill.scaled(sample.alpha);
                        super::hit_test::project_window_shadow(
                            tab,
                            sample.outer,
                            sample.scale,
                            sample.offset,
                        );
                        if let Some(commit) = commit {
                            tab.commit = commit;
                        }
                    }
                    super::SceneElement::Text(text) => {
                        text.project(sample.outer, sample.scale, sample.offset, sample.alpha)
                    }
                    _ => return None,
                }
                Some(element)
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
    ) -> Vec<super::SceneElement> {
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
            borders.push(super::SceneElement::Border(border));
        }
        let mut labels =
            self.tab_text_elements(bar, outer, output, confined, special, clip, transform);
        labels.extend(borders);
        labels
    }
}

fn tab_paint(
    bar: &TabBar,
    member: ViewId,
    focused: Option<ViewId>,
    urgent: bool,
) -> sweets_config::BorderPaint {
    match tab_state(bar, member, focused, urgent) {
        0 => bar.config.focused(),
        1 => bar.config.active(),
        3 => bar.config.urgent(),
        _ => bar.config.inactive(),
    }
}

fn tab_state(bar: &TabBar, member: ViewId, focused: Option<ViewId>, urgent: bool) -> usize {
    if member == bar.shown && focused == Some(bar.shown) {
        0
    } else if urgent {
        3
    } else if member == bar.shown {
        1
    } else {
        2
    }
}
