use smithay::{
    backend::renderer::Color32F,
    backend::renderer::utils::{RendererSurfaceStateUserData, with_renderer_surface_state},
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Point, Rectangle, Serial, Size},
    wayland::{
        compositor::{TraversalAction, with_states, with_surface_tree_downward},
        shell::xdg::{SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData},
    },
};
use tracing::trace;

use crate::{desktop::ViewId, layout::LayoutRect, shell::hit_test::SceneBorder};

use super::visual::ViewVisual;

pub(super) struct View {
    id: ViewId,
    surface: ToplevelSurface,
    configured_size: Option<Size<i32, Logical>>,
    configured_active: bool,
    configured_tiled: bool,
    configured_maximized: bool,
    configured_fullscreen: bool,
    configured_resizing: bool,
    committed_geometry: Option<Rectangle<i32, Logical>>,
    presented_target: Option<(LayoutRect, LayoutRect)>,
    presented_output_name: Option<String>,
    visual: ViewVisual,
}

impl View {
    pub(super) fn new(id: ViewId, surface: ToplevelSurface) -> Self {
        Self {
            id,
            surface,
            configured_size: None,
            configured_active: false,
            configured_tiled: false,
            configured_maximized: false,
            configured_fullscreen: false,
            configured_resizing: false,
            committed_geometry: None,
            presented_target: None,
            presented_output_name: None,
            visual: ViewVisual::new(),
        }
    }

    pub(super) fn id(&self) -> ViewId {
        self.id
    }

    pub(super) fn surface(&self) -> &WlSurface {
        self.surface.wl_surface()
    }

    pub(super) fn state_label(&self, mapped: bool) -> &'static str {
        if mapped { "mapped" } else { "unmapped" }
    }

    pub(super) fn commit(
        &mut self,
        initial_target: Option<LayoutRect>,
        active: bool,
        tiled: bool,
        maximized: bool,
        fullscreen: bool,
    ) -> bool {
        if !self.surface.is_initial_configure_sent() {
            self.apply_pending_state(initial_target, active, tiled, maximized, fullscreen, false);
            let serial = self.surface.send_configure();
            trace!(
                surface = ?self.surface().id(),
                ?serial,
                size = ?self.configured_size,
                "sent initial XDG toplevel configure"
            );
        }

        let mapped = with_renderer_surface_state(self.surface(), |state| state.buffer().is_some())
            .unwrap_or(false);
        self.committed_geometry = mapped.then(|| window_geometry(self.surface()));
        mapped
    }

    pub(super) fn sync_configure(
        &mut self,
        target: Option<LayoutRect>,
        active: bool,
        tiled: bool,
        maximized: bool,
        fullscreen: bool,
        resizing: bool,
    ) -> Option<Serial> {
        let size = protocol_size(target);
        if self.configured_size == size
            && self.configured_active == active
            && self.configured_tiled == tiled
            && self.configured_maximized == maximized
            && self.configured_fullscreen == fullscreen
            && self.configured_resizing == resizing
        {
            return None;
        }

        self.apply_pending_state(target, active, tiled, maximized, fullscreen, resizing);
        self.surface
            .is_initial_configure_sent()
            .then(|| self.surface.send_pending_configure())
            .flatten()
    }

    pub(super) fn surface_location(&self, target: LayoutRect) -> Point<i32, Logical> {
        let geometry_location = self
            .committed_geometry
            .map(|geometry| geometry.loc)
            .unwrap_or_default();
        Point::from(target.location) - geometry_location
    }

    pub(super) fn committed_logical_rect(&self, target: LayoutRect) -> Option<LayoutRect> {
        let committed = self.committed_geometry?;
        Some(LayoutRect::new(
            target.location,
            (
                committed.size.w.max(0).min(target.size.0.max(0)),
                committed.size.h.max(0).min(target.size.1.max(0)),
            ),
        ))
    }

    pub(super) fn committed_outer_rect(
        &self,
        outer: LayoutRect,
        content: LayoutRect,
    ) -> Option<LayoutRect> {
        let committed = self.committed_logical_rect(content)?;
        let horizontal = content.location.0.saturating_sub(outer.location.0);
        let vertical = content.location.1.saturating_sub(outer.location.1);
        Some(LayoutRect::new(
            outer.location,
            (
                committed
                    .size
                    .0
                    .saturating_add(horizontal.saturating_mul(2))
                    .min(outer.size.0),
                committed
                    .size
                    .1
                    .saturating_add(vertical.saturating_mul(2))
                    .min(outer.size.1),
            ),
        ))
    }

    pub(super) fn committed_size(&self) -> Option<(i32, i32)> {
        self.committed_geometry
            .map(|geometry| (geometry.size.w, geometry.size.h))
    }

    pub(super) fn presented_target(&self) -> Option<(LayoutRect, LayoutRect)> {
        self.presented_target
    }

    pub(super) fn presented_output_name(&self) -> Option<&str> {
        self.presented_output_name.as_deref()
    }

    pub(super) fn set_presented_target(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        output_name: String,
    ) {
        self.presented_target = Some((outer, content));
        self.presented_output_name = Some(output_name);
    }

    pub(super) fn clear_presented_target(&mut self) {
        self.presented_target = None;
        self.presented_output_name = None;
    }

    pub(super) fn send_close(&self) {
        self.surface.send_close();
    }

    pub(super) fn send_configure(&self) {
        self.surface.send_configure();
    }

    pub(super) fn resend_configure(&self) -> Option<Serial> {
        self.surface
            .is_initial_configure_sent()
            .then(|| self.surface.send_configure())
    }

    pub(super) fn border_elements(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        color: Color32F,
        output_name: &str,
    ) -> Vec<SceneBorder> {
        self.visual.elements(outer, content, color, output_name)
    }

    pub(super) fn metadata(&self) -> (Option<String>, Option<String>) {
        with_states(self.surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|attributes| attributes.lock().ok())
                .map(|attributes| (attributes.title.clone(), attributes.app_id.clone()))
                .unwrap_or_default()
        })
    }

    fn apply_pending_state(
        &mut self,
        target: Option<LayoutRect>,
        active: bool,
        tiled: bool,
        maximized: bool,
        fullscreen: bool,
        resizing: bool,
    ) {
        let size = protocol_size(target);
        self.surface.with_pending_state(|state| {
            state.size = size;
            state.bounds = size;
            state.fullscreen_output = None;
            if maximized {
                state.states.set(xdg_toplevel::State::Maximized);
            } else {
                state.states.unset(xdg_toplevel::State::Maximized);
            }
            if fullscreen {
                state.states.set(xdg_toplevel::State::Fullscreen);
            } else {
                state.states.unset(xdg_toplevel::State::Fullscreen);
            }
            if !fullscreen && !maximized && (tiled || resizing) {
                state.states.set(xdg_toplevel::State::TiledTop);
                state.states.set(xdg_toplevel::State::TiledBottom);
                state.states.set(xdg_toplevel::State::TiledLeft);
                state.states.set(xdg_toplevel::State::TiledRight);
            } else {
                state.states.unset(xdg_toplevel::State::TiledTop);
                state.states.unset(xdg_toplevel::State::TiledBottom);
                state.states.unset(xdg_toplevel::State::TiledLeft);
                state.states.unset(xdg_toplevel::State::TiledRight);
            }
            if resizing {
                state.states.set(xdg_toplevel::State::Resizing);
            } else {
                state.states.unset(xdg_toplevel::State::Resizing);
            }
            if active {
                state.states.set(xdg_toplevel::State::Activated);
            } else {
                state.states.unset(xdg_toplevel::State::Activated);
            }
        });
        self.configured_size = size;
        self.configured_active = active;
        self.configured_tiled = tiled;
        self.configured_maximized = maximized;
        self.configured_fullscreen = fullscreen;
        self.configured_resizing = resizing;
    }
}

fn protocol_size(target: Option<LayoutRect>) -> Option<Size<i32, Logical>> {
    target
        .filter(|target| target.size.0 > 0 && target.size.1 > 0)
        .map(|target| target.size.into())
}

fn window_geometry(surface: &WlSurface) -> Rectangle<i32, Logical> {
    let bounding_box = surface_tree_bbox(surface);
    with_states(surface, |states| {
        states
            .cached_state
            .get::<SurfaceCachedState>()
            .current()
            .geometry
            .and_then(|geometry| geometry.intersection(bounding_box))
    })
    .unwrap_or(bounding_box)
}

fn surface_tree_bbox(surface: &WlSurface) -> Rectangle<i32, Logical> {
    let mut bounding_box = Rectangle::new((0, 0).into(), (0, 0).into());
    with_surface_tree_downward(
        surface,
        (0, 0).into(),
        |_, states, location: &Point<i32, Logical>| {
            let Some(view) = states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|data| data.lock().ok()?.view())
            else {
                return TraversalAction::SkipChildren;
            };

            let location = *location + view.offset;
            bounding_box = bounding_box.merge(Rectangle::new(location, view.dst));
            TraversalAction::DoChildren(location)
        },
        |_, _, _| {},
        |_, _, _| true,
    );
    bounding_box
}
