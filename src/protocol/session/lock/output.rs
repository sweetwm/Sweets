use smithay::{
    backend::renderer::{
        Color32F, element::solid::SolidColorBuffer, utils::with_renderer_surface_state,
    },
    desktop::{WindowSurfaceType, utils::under_from_surface_tree},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, Size, Transform},
    wayland::session_lock::LockSurface,
};

use crate::shell::{PointerTarget, SceneElement, SceneSolid, SceneSurface, SceneViewImage};

pub(in crate::protocol) struct LockOutput {
    pub(in crate::protocol) output: Output,
    pub(in crate::protocol) size: Size<i32, Logical>,
    cover: SolidColorBuffer,
    pub(in crate::protocol) surface: Option<LockSurface>,
    pub(in crate::protocol) secure_presented: bool,
    scale: f64,
    transform: Transform,
}

impl LockOutput {
    pub(in crate::protocol) fn new(output: Output, size: Size<i32, Logical>) -> Self {
        let scale = output.current_scale().fractional_scale();
        let transform = output.current_transform();
        Self {
            output,
            size,
            cover: SolidColorBuffer::new((size.w, size.h), Color32F::BLACK),
            surface: None,
            secure_presented: false,
            scale,
            transform,
        }
    }

    pub(in crate::protocol) fn resize(&mut self, size: Size<i32, Logical>) -> bool {
        let scale = self.output.current_scale().fractional_scale();
        let transform = self.output.current_transform();
        let changed = self.size != size || self.scale != scale || self.transform != transform;
        self.size = size;
        self.scale = scale;
        self.transform = transform;
        self.cover.resize((size.w, size.h));
        if let Some(surface) = &self.surface {
            configure_surface(surface, &self.output, size);
        }
        changed
    }

    fn geometry(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.output.current_location(), self.size)
    }

    pub(in crate::protocol) fn surface_mapped(&self) -> bool {
        self.surface
            .as_ref()
            .is_some_and(|surface| is_mapped(surface.wl_surface()))
    }

    fn mapped_surface(&self) -> Option<WlSurface> {
        if !self.surface_mapped() {
            return None;
        }
        Some(self.surface.as_ref()?.wl_surface().clone())
    }

    fn scene_surface(&self) -> Option<SceneSurface> {
        Some(SceneSurface {
            snapshot_opacity: None,
            surface: self.mapped_surface()?,
            location: self.output.current_location(),
            clip: Some(self.geometry()),
            visibility: None,
            output_name: self.output.name(),
            image: SceneViewImage::Unrelated,
            damage_policy: Default::default(),
            rounding: None,
            border_ring: None,
            opacity: 1.0,
            protocol_blur: None,
            optimized_blur_source: false,
            exclusive_output: false,
            special: false,
        })
    }

    pub(in crate::protocol) fn scene_elements(&self) -> Vec<SceneElement> {
        let mut elements = self
            .scene_surface()
            .map(SceneElement::Surface)
            .into_iter()
            .collect::<Vec<_>>();
        elements.push(SceneElement::Solid(SceneSolid {
            buffer: self.cover.clone(),
            location: self.output.current_location(),
            output_name: self.output.name(),
        }));
        elements
    }

    pub(in crate::protocol) fn scene_surface_element(&self) -> Option<SceneSurface> {
        self.scene_surface()
    }

    pub(in crate::protocol) fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        let root = self.mapped_surface()?;
        if !self.geometry().to_f64().contains(point) {
            return None;
        }
        under_from_surface_tree(
            &root,
            point,
            self.output.current_location(),
            WindowSurfaceType::ALL,
        )
        .map(|(surface, location)| PointerTarget {
            surface: Some(surface),
            location: location.to_f64(),
            focus_surface: root,
            resize_edge: None,
            tab: None,
        })
    }

    pub(in crate::protocol) fn focus_surface(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<WlSurface> {
        self.geometry()
            .to_f64()
            .contains(point)
            .then(|| self.mapped_surface())
            .flatten()
    }

    pub(in crate::protocol) fn mapped_surface_anywhere(&self) -> Option<WlSurface> {
        self.mapped_surface()
    }
}

pub(in crate::protocol) fn configure_surface(
    surface: &LockSurface,
    output: &Output,
    size: Size<i32, Logical>,
) {
    surface.with_pending_state(|state| {
        state.size = Some(Size::from((size.w.max(1) as u32, size.h.max(1) as u32)));
    });
    crate::protocol::surface_state::sync_surface_tree_state(surface.wl_surface(), output);
    surface.send_configure();
}

fn is_mapped(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}
