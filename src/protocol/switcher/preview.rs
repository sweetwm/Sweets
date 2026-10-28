use crate::protocol::State;

impl State {
    pub(crate) fn switcher_preview_contains_surface(
        &self,
        surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    ) -> bool {
        !self.is_session_locked()
            && self
                .switcher_overlay
                .preview()
                .is_some_and(|(id, _, _, _)| {
                    self.shell.preview_root(id).is_some_and(|root| {
                        crate::protocol::surface_state::surface_tree_contains(root, surface)
                    })
                })
    }

    pub(crate) fn switcher_preview_is_blocked(
        &self,
        output: &str,
        purpose: crate::capture::ScenePurpose,
    ) -> bool {
        self.switcher_overlay
            .preview()
            .is_some_and(|(id, name, _, _)| {
                name == output && self.shell.preview_is_blocked(id, purpose)
            })
    }

    pub(crate) fn switcher_scene_elements(
        &self,
        purpose: crate::capture::ScenePurpose,
    ) -> Vec<crate::shell::SceneElement> {
        use crate::{
            desktop::overview::TileProjection,
            layout::LayoutRect,
            shell::{SceneElement, SceneProjectedRun},
        };
        use smithay::utils::Rectangle;
        let mut elements = self.switcher_overlay.scene_elements();
        let Some((id, name, area, background)) = self.switcher_overlay.preview() else {
            return elements;
        };
        let Some(output) = self
            .outputs
            .iter()
            .find(|output| output.output.name() == name)
        else {
            return elements;
        };
        let Some(scene) = self.shell.window_preview_scene(id, name, purpose) else {
            return elements;
        };
        let scale = output.output.current_scale().fractional_scale();
        let origin = output.output.current_location();
        let tile = Rectangle::new(area.loc - origin, area.size).to_physical_precise_round(scale);
        let projection = TileProjection::fitted(
            LayoutRect::new((0, 0), (scene.logical_size.w, scene.logical_size.h)),
            tile,
            LayoutRect::new((origin.x, origin.y), (output.size.w, output.size.h)),
            scale,
        )
        .with_max_scale(1.0);
        elements.insert(
            0,
            SceneElement::Projected(Box::new(SceneProjectedRun {
                role: crate::shell::ProjectionRole::Preview {
                    purpose,
                    background: background.clone(),
                    blocked: scene.blocked,
                },
                output_name: name.to_owned(),
                projection,
                elements: scene.elements,
            })),
        );
        elements
    }
}
