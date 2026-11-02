//! surface output attribution shared by display backends

use std::collections::HashMap;

use smithay::{
    backend::renderer::element::{
        Id, PrimaryScanoutOutput, RenderElementStates, default_primary_scanout_output_compare,
        utils::select_dmabuf_feedback,
    },
    desktop::utils::{
        send_dmabuf_feedback_surface_tree, surface_primary_scanout_output,
        with_surfaces_surface_tree,
    },
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::Rectangle,
    wayland::dmabuf::DmabufFeedback,
};

use super::State;

impl State {
    /// updates surface attribution and DMA-BUF feedback after native composition
    pub(crate) fn apply_output_render_state(
        &mut self,
        output: &Output,
        states: &RenderElementStates,
        render_feedback: &DmabufFeedback,
        scanout_feedback: &DmabufFeedback,
        submitted: bool,
    ) {
        for surface in self.update_output_primary_state(output, states) {
            send_dmabuf_feedback_surface_tree(
                &surface,
                output,
                surface_primary_scanout_output,
                |surface, _| {
                    select_dmabuf_feedback(surface, states, render_feedback, scanout_feedback)
                },
            );
        }
        if submitted {
            self.record_output_render_submission(output, states);
        }
    }

    /// applies the display's surface attribution before delivering callbacks
    pub(crate) fn update_output_primary_state(
        &self,
        output: &Output,
        states: &RenderElementStates,
    ) -> Vec<WlSurface> {
        let roots = self.rendered_surface_outputs();
        let mut visible = Vec::new();
        for (root, candidates) in roots {
            if !candidates.contains(output) {
                continue;
            }
            with_surfaces_surface_tree(&root, |surface, data| {
                let primary = data
                    .data_map
                    .get_or_insert_threadsafe(std::sync::Mutex::<PrimaryScanoutOutput>::default);
                let mut primary = primary
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                update_primary(
                    &mut primary,
                    Id::from_wayland_resource(surface),
                    output,
                    states,
                    &candidates,
                );
            });
            visible.push(root);
        }
        visible
    }

    fn rendered_surface_outputs(&self) -> Vec<(WlSurface, Vec<Output>)> {
        #[expect(
            clippy::mutable_key_type,
            reason = "Id hashes immutable resource identity, not the alive flag"
        )]
        let mut roots = HashMap::<Id, (WlSurface, Vec<Output>)>::new();
        for surface in self.scene_surfaces() {
            let (_, candidates) = roots
                .entry(Id::from_wayland_resource(&surface.surface))
                .or_insert_with(|| (surface.surface.clone(), Vec::new()));
            for entry in self.outputs.iter().filter(|entry| entry.frame.is_active()) {
                let geometry = Rectangle::new(entry.output.current_location(), entry.size);
                if surface.visible_on_output(&entry.output.name(), geometry)
                    && !candidates.contains(&entry.output)
                {
                    candidates.push(entry.output.clone());
                }
            }
        }
        for entry in self.outputs.iter().filter(|entry| entry.frame.is_active()) {
            let geometry = Rectangle::new(entry.output.current_location(), entry.size);
            if geometry.to_f64().contains(self.input.pointer_location)
                && let Some(surface) = self.cursor_surface()
            {
                roots
                    .entry(Id::from_wayland_resource(surface))
                    .or_insert_with(|| (surface.clone(), Vec::new()))
                    .1
                    .push(entry.output.clone());
            }
            if self.dnd_icon_on_output(geometry)
                && let Some(surface) = self.dnd_icon_surface()
            {
                roots
                    .entry(Id::from_wayland_resource(surface))
                    .or_insert_with(|| (surface.clone(), Vec::new()))
                    .1
                    .push(entry.output.clone());
            }
        }
        roots.into_values().collect()
    }

    /// attributes a submitted frame to its live surface roots for diagnostics
    pub(crate) fn record_output_render_submission(
        &mut self,
        output: &Output,
        states: &RenderElementStates,
    ) {
        if !self.frame_diagnostics.is_enabled()
            || !self.outputs.iter().any(|entry| entry.output == *output)
        {
            return;
        }
        self.frame_diagnostics
            .begin_output_submission(&output.name());
        for (root, candidates) in self.rendered_surface_outputs() {
            if candidates.contains(output) {
                self.frame_diagnostics
                    .record_rendered_surface_tree(&output.name(), &root, states);
            }
        }
    }
}

fn update_primary(
    primary: &mut PrimaryScanoutOutput,
    id: Id,
    output: &Output,
    states: &RenderElementStates,
    candidates: &[Output],
) {
    if let Some(previous) = primary
        .current_output()
        .filter(|previous| !candidates.contains(previous))
    {
        // animation textures can hide a live surface ID after it leaves its old output
        tracing::debug!(element = ?id, previous_output = previous.name(), next_output = output.name(),
            "cleared primary output after the surface left its presentation");
        primary.update_from_render_element_states(
            id.clone(),
            &previous,
            None,
            &RenderElementStates::default(),
            default_primary_scanout_output_compare,
        );
    }
    primary.update_from_render_element_states(
        id,
        output,
        None,
        states,
        default_primary_scanout_output_compare,
    );
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::renderer::element::{
            Id, PrimaryScanoutOutput, RenderElementPresentationState, RenderElementState,
            RenderElementStates,
        },
        output::{Mode, Output, PhysicalProperties, Subpixel},
    };

    use super::update_primary;

    #[test]
    fn snapshot_handoff_clears_an_active_output_the_surface_left() {
        let fast = output("DP-2", 144_000);
        let slow = output("DP-1", 60_000);
        let id = Id::new();
        let rendered = rendered(id.clone());
        let mut primary = PrimaryScanoutOutput::default();
        update_primary(
            &mut primary,
            id.clone(),
            &fast,
            &rendered,
            std::slice::from_ref(&fast),
        );

        update_primary(
            &mut primary,
            id.clone(),
            &slow,
            &RenderElementStates::default(),
            std::slice::from_ref(&slow),
        );
        assert_eq!(primary.current_output(), None);

        update_primary(
            &mut primary,
            id,
            &slow,
            &rendered,
            std::slice::from_ref(&slow),
        );
        assert_eq!(primary.current_output(), Some(slow));
    }

    #[test]
    fn spanning_surface_keeps_smithays_refresh_preference() {
        let fast = output("DP-2", 144_000);
        let slow = output("DP-1", 60_000);
        let id = Id::new();
        let states = rendered(id.clone());
        let candidates = [fast.clone(), slow.clone()];
        let mut primary = PrimaryScanoutOutput::default();
        update_primary(&mut primary, id.clone(), &fast, &states, &candidates);
        update_primary(&mut primary, id, &slow, &states, &candidates);
        assert_eq!(primary.current_output(), Some(fast));
    }

    #[test]
    fn retired_output_with_the_same_name_cannot_keep_an_unrendered_surface() {
        let retired = output("DP-1", 60_000);
        let replacement = output("DP-1", 60_000);
        let id = Id::new();
        let mut primary = PrimaryScanoutOutput::default();
        update_primary(
            &mut primary,
            id.clone(),
            &retired,
            &rendered(id.clone()),
            std::slice::from_ref(&retired),
        );
        update_primary(
            &mut primary,
            id,
            &replacement,
            &RenderElementStates::default(),
            std::slice::from_ref(&replacement),
        );
        assert_eq!(primary.current_output(), None);
    }

    fn rendered(id: Id) -> RenderElementStates {
        RenderElementStates {
            states: [(
                id,
                RenderElementState {
                    visible_area: 100,
                    presentation_state: RenderElementPresentationState::Rendering { reason: None },
                    needs_capture: false,
                },
            )]
            .into(),
        }
    }

    fn output(name: &str, refresh: i32) -> Output {
        let output = Output::new(
            name.to_owned(),
            PhysicalProperties {
                size: (600, 340).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Test".to_owned(),
                serial_number: "Test".to_owned(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (2560, 1440).into(),
                refresh,
            }),
            None,
            None,
            None,
        );
        output
    }
}
