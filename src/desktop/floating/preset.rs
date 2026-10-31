use sweets_config::FloatingGeometryPreset;

use super::geometry::{position_geometry, resolve_length};
use super::{AspectRatio, ResizeAxis, ResizeEdge, aspect_size, clamp_recoverable};
use crate::{
    desktop::{DesktopState, ViewId},
    layout::LayoutRect,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FloatingPresetError {
    IneligibleTarget,
    ActiveResize,
    InputOwned,
}

impl FloatingPresetError {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::IneligibleTarget => {
                "window must be visible, floating, non-covering and free of a move grab"
            }
            Self::ActiveResize => "floating geometry is unavailable during an active resize",
            Self::InputOwned => {
                "floating geometry is unavailable during secure lock or a pointer grab"
            }
        }
    }
}

impl std::fmt::Display for FloatingPresetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for FloatingPresetError {}

impl DesktopState {
    pub(crate) fn focused_floating_preset(
        &self,
        preset: &FloatingGeometryPreset,
        pointer: Option<(f64, f64)>,
    ) -> Option<(ViewId, LayoutRect)> {
        let id = self.focused()?;
        self.floating_preset(id, preset, pointer)
            .inspect_err(|reason| tracing::debug!(?id, reason = %reason, "floating preset refused"))
            .ok()
            .flatten()
            .map(|geometry| (id, geometry))
    }

    pub(crate) fn floating_preset(
        &self,
        id: ViewId,
        preset: &FloatingGeometryPreset,
        pointer: Option<(f64, f64)>,
    ) -> Result<Option<LayoutRect>, FloatingPresetError> {
        let (index, target, bounds) = self
            .floating_target(id)
            .ok_or(FloatingPresetError::IneligibleTarget)?;
        let border = self.border_width(id).saturating_mul(2);
        let size = (
            preset.width().map_or(target.size.0, |width| {
                resolve_length(width, bounds.size.0).saturating_add(border)
            }),
            preset.height().map_or(target.size.1, |height| {
                resolve_length(height, bounds.size.1).saturating_add(border)
            }),
        );
        let size = if self.keep_aspect_ratio(id) {
            AspectRatio::from_outer(target.size, border)
                .map_or(size, |aspect| preset_aspect_size(preset, aspect, size))
        } else {
            size
        };
        let geometry = self.constrain_floating_geometry(
            id,
            LayoutRect::new(target.location, size),
            ResizeEdge::new(false, true, false, true),
        );
        let geometry = preset.position().map_or(geometry, |position| {
            let output = self.full_bounds_for_workspace(self.views[index].workspace);
            position_geometry(bounds, output, geometry.size, position, pointer)
        });
        let geometry = clamp_recoverable(geometry, bounds);
        Ok((target != geometry).then_some(geometry))
    }

    pub(crate) fn apply_floating_preset(&mut self, id: ViewId, geometry: LayoutRect) -> bool {
        let Some((index, target, _)) = self.floating_target(id) else {
            return false;
        };
        self.commit_floating_geometry(index, target, geometry)
    }
}

fn preset_aspect_size(
    preset: &FloatingGeometryPreset,
    aspect: AspectRatio,
    size: (i32, i32),
) -> (i32, i32) {
    let driver = match (preset.width(), preset.height()) {
        (None, None) => return size,
        (None, Some(_)) => ResizeAxis::Vertical,
        (Some(_), None) => ResizeAxis::Horizontal,
        (Some(_), Some(_)) => {
            let content = (
                size.0.saturating_sub(aspect.border),
                size.1.saturating_sub(aspect.border),
            );
            if i64::from(content.0) * i64::from(aspect.content.1)
                <= i64::from(content.1) * i64::from(aspect.content.0)
            {
                ResizeAxis::Horizontal
            } else {
                ResizeAxis::Vertical
            }
        }
    };
    aspect_size(aspect, size, driver)
}

#[cfg(test)]
mod tests {
    use crate::{
        desktop::{DesktopState, OutputDescriptor},
        layout::LayoutRect,
    };
    use sweets_config::{BindingAction, ViewIdentity};

    #[test]
    fn presets_constrain_before_anchoring_and_retain_partial_geometry() {
        let config = sweets_config::load_source(std::path::Path::new("/test/preset.lua"), br#"
            sweets.window_rule({app_id="subject", floating=true, min_size={300,200}, max_size={700,500}})
            sweets.bind('F9','set_floating_geometry',{width=0.9,height=0.8,position='bottom-right'})
            sweets.bind('F10','set_floating_geometry',{height=250})
        "#).expect("valid geometry policy");
        let presets: Vec<_> = config
            .bindings()
            .iter()
            .filter_map(|binding| match binding.action() {
                BindingAction::SetFloatingGeometry(preset) => Some(preset),
                _ => None,
            })
            .collect();
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((1400, -200), (1000, 800)),
        )]);
        let id = desktop.create_view(true).expect("workspace");
        let policy = config
            .resolve_opening_policy(&ViewIdentity::xdg(
                Some("subject".into()),
                None,
                false,
                false,
            ))
            .expect("opening policy");
        desktop.apply_opening_policy(id, &policy, true, None);
        assert!(desktop.map_view(id));
        let first = presets
            .iter()
            .copied()
            .find(|preset| preset.width().is_some())
            .expect("sized preset");
        let (_, rect) = desktop
            .focused_floating_preset(first, None)
            .expect("changed preset");
        assert_eq!(rect, LayoutRect::new((1696, 96), (704, 504)));
        assert!(desktop.apply_floating_preset(id, rect));
        assert!(desktop.focused_floating_preset(first, None).is_none());
        let partial = presets
            .iter()
            .copied()
            .find(|preset| preset.width().is_none())
            .expect("partial preset");
        let (_, smaller) = desktop
            .focused_floating_preset(partial, None)
            .expect("partial resize");
        assert_eq!(smaller, LayoutRect::new(rect.location, (704, 254)));
        assert!(desktop.apply_floating_preset(id, smaller));
        let background = desktop.create_view(true).expect("background window");
        assert!(desktop.map_view(background));
        let focus = desktop.focused();
        let order: Vec<_> = desktop.stacking_top_to_bottom().collect();
        let selected = desktop.selected_output_name().map(str::to_owned);
        let rectangle = desktop
            .floating_preset(id, first, None)
            .expect("eligible unfocused target")
            .expect("changed background preset");
        assert!(desktop.apply_floating_preset(id, rectangle));
        assert_eq!(desktop.focused(), focus);
        assert_eq!(desktop.stacking_top_to_bottom().collect::<Vec<_>>(), order);
        assert_eq!(desktop.selected_output_name(), selected.as_deref());
        assert_eq!(desktop.floating_preset(id, first, None), Ok(None));
        assert!(desktop.set_minimized(id, true));
        assert!(desktop.floating_preset(id, first, None).is_err());
        assert!(desktop.set_minimized(id, false));
        assert!(desktop.focus(id));
        assert!(desktop.set_fullscreen(id, None, true));
        assert!(desktop.focused_floating_preset(first, None).is_none());
    }
}
