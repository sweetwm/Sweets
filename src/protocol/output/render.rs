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
use crate::shell::SceneSurface;

pub(crate) struct FinishedScene {
    applied_commits: u64,
    surfaces: Vec<SceneSurface>,
}

impl State {
    /// updates surface attribution and DMA-BUF feedback after native composition
    pub(crate) fn apply_output_render_state(
        &self,
        output: &Output,
        scene: &[SceneSurface],
        states: &RenderElementStates,
        render_feedback: &DmabufFeedback,
        scanout_feedback: &DmabufFeedback,
    ) {
        for surface in self.update_output_primary_state(output, scene, states) {
            send_dmabuf_feedback_surface_tree(
                &surface,
                output,
                surface_primary_scanout_output,
                |surface, _| {
                    select_dmabuf_feedback(surface, states, render_feedback, scanout_feedback)
                },
            );
        }
    }

    /// applies the display's surface attribution before delivering callbacks
    pub(crate) fn update_output_primary_state(
        &self,
        output: &Output,
        scene: &[SceneSurface],
        states: &RenderElementStates,
    ) -> Vec<WlSurface> {
        let roots = self.rendered_surface_outputs(scene);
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

    /// The scene for finishing the outputs of one round. `kept` holds it between them, and the
    /// caller clears `kept` when it accepts a sample. An applied commit is noticed here
    pub(crate) fn finished_scene<'a>(
        &self,
        kept: &'a mut Option<FinishedScene>,
    ) -> &'a [SceneSurface] {
        if kept
            .as_ref()
            .is_some_and(|scene| scene.applied_commits != self.applied_commits)
        {
            *kept = None;
        }
        &kept
            .get_or_insert_with(|| FinishedScene {
                applied_commits: self.applied_commits,
                surfaces: self.scene_surfaces(),
            })
            .surfaces
    }

    fn rendered_surface_outputs(&self, scene: &[SceneSurface]) -> Vec<(WlSurface, Vec<Output>)> {
        #[expect(
            clippy::mutable_key_type,
            reason = "Id hashes immutable resource identity, not the alive flag"
        )]
        let mut roots = HashMap::<Id, (WlSurface, Vec<Output>)>::new();
        for surface in scene {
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
        for (root, candidates) in self.rendered_surface_outputs(&self.scene_surfaces()) {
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
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        sync::Arc,
    };

    use smithay::reexports::wayland_server::Display;

    use super::{FinishedScene, SceneSurface, State};
    use crate::shell::{SceneViewImage, SurfaceDamagePolicy};

    /// a client with one surface, object 4, and a way to send its requests
    fn surface_client() -> (State, impl FnMut(&mut State, &[u32]) -> Vec<u8>) {
        let mut display = Display::<State>::new().expect("test Wayland display");
        let config = sweets_config::Config::default();
        let (_worker, loader, _results) =
            crate::cursor::CursorWorker::start().expect("test cursor worker");
        let cursor = crate::cursor::CursorThemeState::new(config.cursor(), loader);
        let mut state =
            State::new(&display.handle(), &config, cursor, None, false).expect("test state");
        let (socket, mut peer) = UnixStream::pair().expect("test socket pair");
        peer.set_nonblocking(true).expect("nonblocking peer");
        let data = state.new_connection_data(&socket);
        display
            .handle()
            .insert_client(socket, Arc::new(data))
            .expect("test client");
        let mut request = move |state: &mut State, words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
            peer.write_all(&bytes).expect("request written");
            display.dispatch_clients(state).expect("client requests");
            display.flush_clients().expect("client events");
            let mut events = Vec::new();
            let _ = peer.read_to_end(&mut events);
            events
        };
        // wl_display.get_registry, whose events carry a name before each interface
        let globals = request(&mut state, &[1, 12 << 16 | 1, 2]);
        let interface = b"wl_compositor\0\0\0";
        let at = (0..globals.len())
            .find(|at| globals[*at..].starts_with(interface))
            .expect("wl_compositor global");
        let word = |bytes: &[u8]| u32::from_ne_bytes(bytes.try_into().expect("word"));
        let mut bind = vec![2, 40 << 16, word(&globals[at - 8..at - 4]), 14];
        bind.extend(interface.as_chunks::<4>().0.iter().map(|text| word(text)));
        bind.extend([1, 3]);
        request(&mut state, &bind);
        // wl_compositor.create_surface
        request(&mut state, &[3, 12 << 16, 4]);
        (state, request)
    }

    #[test]
    fn a_kept_scene_is_built_again_after_a_commit() {
        let (mut state, mut request) = surface_client();
        // room for 99 surfaces marks the scene that was kept
        let mut kept = Some(FinishedScene {
            applied_commits: state.applied_commits,
            surfaces: Vec::with_capacity(99),
        });
        state.finished_scene(&mut kept);
        assert_eq!(kept.as_ref().expect("kept").surfaces.capacity(), 99);
        // wl_surface.commit
        request(&mut state, &[4, 8 << 16 | 6]);
        state.finished_scene(&mut kept);
        assert_ne!(kept.as_ref().expect("rebuilt").surfaces.capacity(), 99);
    }

    #[test]
    fn a_window_redraws_only_the_outputs_that_show_it() {
        let (mut state, _request) = surface_client();
        let outputs = [0, 100, 200].map(|x| {
            let output = output(&format!("DP-{x}"), 60_000);
            output.change_current_state(None, None, None, Some((x, 0).into()));
            (output, (100, 100).into())
        });
        state.sync_outputs(&state.display_handle.clone(), outputs.to_vec());
        let surface = state.surfaces[0].upgrade().expect("test surface");
        let mut redrawn = |x, width| {
            state.take_redraw_requested();
            let window = SceneSurface {
                surface: surface.clone(),
                location: (x, 0).into(),
                clip: None,
                visibility: Some(Rectangle::new((x, 0).into(), (width, 50).into())),
                output_name: "DP-0".to_owned(),
                image: SceneViewImage::Unrelated,
                damage_policy: SurfaceDamagePolicy::Tracked,
                rounding: None,
                border_ring: None,
                opacity: 1.0,
                snapshot_opacity: None,
                protocol_blur: None,
                optimized_blur_source: false,
                exclusive_output: false,
                special: false,
            };
            let shown = state.request_window_redraw(&[window]);
            let every_output = state.take_redraw_requested();
            let one_by_one = std::iter::from_fn(|| state.take_output_redraw())
                .map(|output| output.current_location().x)
                .collect::<Vec<_>>();
            (shown, every_output, one_by_one)
        };
        assert_eq!(redrawn(110, 50), (true, false, vec![100]));
        assert_eq!(redrawn(90, 20), (true, false, vec![0, 100]));
        assert_eq!(redrawn(90, 200), (true, true, vec![]));
        assert_eq!(redrawn(300, 50), (false, false, vec![]));
    }

    use smithay::{
        backend::renderer::element::{
            Id, PrimaryScanoutOutput, RenderElementPresentationState, RenderElementState,
            RenderElementStates,
        },
        output::{Mode, Output, PhysicalProperties, Subpixel},
        utils::Rectangle,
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
