use super::{
    geometry::{tab_content_rectangle, tab_rectangle},
    tab_state,
};
use crate::{
    desktop::{GroupId, TabBar, ViewId},
    layout::LayoutRect,
    shell::{BorderFill, SceneBorder, SceneElement, SceneFillKind, ShellState, hit_test},
};
use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Logical, Rectangle},
};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::shell) struct TabVisuals(HashMap<(GroupId, ViewId), TabVisual>);

struct TabVisual {
    id: Id,
    outline: Id,
    commit: CommitCounter,
    fade: crate::shell::appearance::border::BorderFade,
    last: Option<TabParameters>,
}

#[derive(PartialEq)]
struct TabParameters {
    geometry: Rectangle<i32, Logical>,
    fill: BorderFill,
    radius: sweets_config::CornerRadius,
    outline: Option<OutlineParameters>,
    clip: Option<Rectangle<i32, Logical>>,
    output_name: String,
    confined: bool,
    special: bool,
}

impl Default for TabVisual {
    fn default() -> Self {
        Self {
            id: Id::new(),
            outline: Id::new(),
            commit: Default::default(),
            fade: Default::default(),
            last: None,
        }
    }
}

#[derive(PartialEq)]
struct OutlineParameters {
    geometry: Rectangle<i32, Logical>,
    fill: BorderFill,
    radius: Option<sweets_config::CornerRadius>,
    width: i32,
}

impl ShellState {
    pub(in crate::shell) fn tab_fades_live(&self) -> bool {
        self.tab_visuals
            .0
            .values()
            .any(|visual| visual.fade.is_live())
    }
    pub(in crate::shell) fn settle_tab_fades(&mut self) -> bool {
        self.tab_visuals
            .0
            .values_mut()
            .fold(false, |changed, visual| changed | visual.fade.settle())
    }
    pub(in crate::shell) fn forget_tab_fades(&mut self) {
        for visual in self.tab_visuals.0.values_mut() {
            visual.fade.forget();
        }
    }

    pub(in crate::shell) fn prepare_tab_frame(&mut self, sampled_at: std::time::Duration) -> bool {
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

    /// chrome is separate from the window image and uses the drawn outer sample
    #[expect(
        clippy::too_many_arguments,
        reason = "chrome shares its owner's complete scene placement"
    )]
    pub(in crate::shell) fn tab_elements(
        &mut self,
        bar: &TabBar,
        outer: LayoutRect,
        output: &str,
        confined: bool,
        special: bool,
        clip: Option<Rectangle<i32, Logical>>,
        transform: Option<(LayoutRect, f64, (i32, i32), f32)>,
    ) -> Vec<SceneElement> {
        let focus = self.visually_focused_view();
        let mut fills = Vec::with_capacity(bar.members.len() * 2);
        for (index, member) in bar.members.iter().enumerate() {
            let geometry = tab_rectangle(bar, outer, index);
            if geometry.size.0 <= 0 || geometry.size.1 <= 0 {
                continue;
            }
            let content = tab_content_rectangle(bar, outer, index);
            let width = content.location.0 - geometry.location.0;
            let radius = bar.config.corner_radius();
            let paint = tab_paint(bar, *member, focus, self.desktop.is_urgent(*member));
            let visual = self.tab_visuals.0.entry((bar.group, *member)).or_default();
            let rect = Rectangle::new(content.location.into(), content.size.into());
            let mut fill = SceneBorder {
                id: visual.id.clone(),
                commit: visual.commit,
                kind: SceneFillKind::Whole,
                fill: visual
                    .fade
                    .fill(BorderFill::from_config(paint))
                    .on_monitor(|| self.desktop.output_bounds(output)),
                geometry: rect,
                shape: rect,
                content: rect,
                content_radius: sweets_config::CornerRadius::uniform(
                    radius.saturating_sub(width as u16),
                ),
                outer_radius: None,
                width: 0,
                primary: false,
                output_name: output.to_owned(),
                exclusive_output: confined,
                snapshot_owner: None,
                special,
                clip,
            };
            let mut outline = (width > 0).then(|| {
                let shape = Rectangle::new(geometry.location.into(), geometry.size.into());
                SceneBorder {
                    id: visual.outline.clone(),
                    kind: SceneFillKind::Ring,
                    fill: BorderFill::from_config(bar.config.border_color())
                        .on_monitor(|| self.desktop.output_bounds(output)),
                    geometry: shape,
                    shape,
                    outer_radius: Some(sweets_config::CornerRadius::uniform(radius)),
                    width,
                    primary: true,
                    ..fill.clone()
                }
            });
            for element in std::iter::once(&mut fill).chain(outline.iter_mut()) {
                if let Some((anchor, scale, offset, alpha)) = transform {
                    hit_test::project_window_shadow(element, anchor, scale, offset);
                    element.fill = element.fill.scaled(alpha);
                }
            }
            let parameters = TabParameters {
                geometry: fill.geometry,
                fill: fill.fill,
                radius: fill.content_radius,
                outline: outline.as_ref().map(|outline| OutlineParameters {
                    geometry: outline.geometry,
                    fill: outline.fill,
                    radius: outline.outer_radius,
                    width: outline.width,
                }),
                clip,
                output_name: output.to_owned(),
                confined,
                special,
            };
            if visual.last.as_ref() != Some(&parameters) {
                visual.commit.increment();
                visual.last = Some(parameters);
            }
            for mut element in outline.into_iter().chain(std::iter::once(fill)) {
                element.commit = visual.commit;
                fills.push(SceneElement::Border(element));
            }
        }
        let mut labels =
            self.tab_text_elements(bar, outer, output, confined, special, clip, transform);
        labels.extend(fills);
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
        0 => bar.config.focused(bar.locked),
        1 => bar.config.active(bar.locked),
        3 => bar.config.urgent(),
        _ => bar.config.inactive(bar.locked),
    }
}
