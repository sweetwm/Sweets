use std::{error::Error as StdError, fmt, time::Instant};

use smithay::{
    backend::{
        renderer::{ImportEgl, damage::OutputDamageTracker, gles::GlesRenderer},
        winit::{self, WinitEventLoop, WinitGraphicsBackend},
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        wayland_server::DisplayHandle,
        winit::{dpi::LogicalSize, window::Window},
    },
    utils::{Logical, Size, Transform},
};
use tracing::{debug, trace};

use crate::{
    desktop::{OutputPlacement, OutputPlacementInput},
    rendering::{CursorRenderer, CursorSnapshot, output_geometry},
    shell::SceneSurface,
};

const REFRESH_MILLIHZ: i32 = 60_000;

pub(crate) struct NestedBackend {
    graphics: WinitGraphicsBackend<GlesRenderer>,
    output: Output,
    damage_tracker: OutputDamageTracker,
    cursor_renderer: CursorRenderer,
    clear_color: [f32; 4],
    started_at: Instant,
}

impl NestedBackend {
    pub(crate) fn new(
        display: &DisplayHandle,
        clear_color: [f32; 4],
    ) -> Result<(Self, WinitEventLoop), Error> {
        let attributes = Window::default_attributes()
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            .with_title("Sweets");
        let (mut graphics, event_source) = winit::init_from_attributes::<GlesRenderer>(attributes)
            .context("initializing the nested winit backend")?;

        if let Err(error) = graphics.renderer().bind_wl_display(display) {
            trace!(%error, "legacy EGL Wayland display binding is unavailable");
        } else {
            debug!("bound the nested renderer to the Wayland display");
        }

        let output = Output::new(
            "sweets-nested-1".to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Nested".to_owned(),
                serial_number: "Unknown".to_owned(),
            },
        );
        let mode = Mode {
            size: graphics.window_size(),
            refresh: REFRESH_MILLIHZ,
        };
        output.change_current_state(
            Some(mode),
            // Winit's framebuffer is vertically inverted relative to output
            // coordinates at this Smithay revision.
            Some(Transform::Flipped180),
            Some(Scale::Integer(1)),
            Some((0, 0).into()),
        );
        output.set_preferred(mode);

        Ok((
            Self {
                graphics,
                damage_tracker: OutputDamageTracker::from_output(&output),
                cursor_renderer: CursorRenderer::new(),
                clear_color,
                output,
                started_at: Instant::now(),
            },
            event_source,
        ))
    }

    pub(crate) fn output(&self) -> &Output {
        &self.output
    }

    pub(crate) fn logical_size(&self) -> Size<i32, Logical> {
        let size = self.graphics.window_size();
        (size.w, size.h).into()
    }

    pub(crate) fn placement_inputs(&self) -> Vec<OutputPlacementInput> {
        let size = self.logical_size();
        vec![OutputPlacementInput::new(
            self.output.name(),
            (size.w, size.h),
        )]
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        let Some(placement) = placements
            .iter()
            .find(|placement| placement.name() == self.output.name())
        else {
            return false;
        };
        let current = self.output.current_location();
        if (current.x, current.y) == placement.location() {
            return false;
        }
        self.output
            .change_current_state(None, None, None, Some(placement.location().into()));
        true
    }

    pub(crate) fn elapsed(&self) -> std::time::Duration {
        self.started_at.elapsed()
    }

    pub(crate) fn request_redraw(&self) {
        self.graphics.window().request_redraw();
    }

    pub(crate) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
    }

    pub(crate) fn resize(&mut self, size: Size<i32, smithay::utils::Physical>) {
        if size.w <= 0 || size.h <= 0 {
            return;
        }

        let mode = Mode {
            size,
            refresh: REFRESH_MILLIHZ,
        };
        self.output
            .change_current_state(Some(mode), None, None, None);
        self.output.set_preferred(mode);
    }

    pub(crate) fn render(
        &mut self,
        surfaces: &[SceneSurface],
        cursor: &CursorSnapshot,
    ) -> Result<(), Error> {
        let geometry = output_geometry(self.output.current_location(), self.logical_size());
        let result = {
            let (renderer, mut framebuffer) = self
                .graphics
                .bind()
                .context("binding the nested framebuffer")?;
            let elements = self.cursor_renderer.scene_elements(
                renderer,
                surfaces,
                cursor,
                geometry,
                &self.output.name(),
            );

            self.damage_tracker
                .render_output(renderer, &mut framebuffer, 0, &elements, self.clear_color)
                .context("rendering the nested output")?
        };

        if let Some(damage) = result.damage {
            self.graphics
                .submit(Some(damage))
                .context("submitting the nested output")?;
            trace!(rectangles = damage.len(), "submitted nested output frame");
        } else {
            trace!("skipped nested output frame without damage");
        }

        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct Error {
    operation: &'static str,
    source: Box<dyn StdError>,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.operation, self.source)
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self.source.as_ref())
    }
}

trait ResultContext<T> {
    fn context(self, operation: &'static str) -> Result<T, Error>;
}

impl<T, E> ResultContext<T> for Result<T, E>
where
    E: StdError + 'static,
{
    fn context(self, operation: &'static str) -> Result<T, Error> {
        self.map_err(|source| Error {
            operation,
            source: Box::new(source),
        })
    }
}
