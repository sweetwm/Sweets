use std::collections::VecDeque;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            ImportMem,
            element::{Element, Id, Kind, RenderElement, UnderlyingStorage, memory::MemoryBuffer},
            gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture},
            utils::CommitCounter,
        },
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Transform, user_data::UserDataMap},
    wayland::shm::{shm_format_to_fourcc, with_buffer_contents},
};
use tracing::debug;

use crate::color::pq::encode_argb8888;

/// animation frames stay encoded while they cycle, a cursor change costs one encode
const CACHED_IMAGES: usize = 32;

/// cursor image encoded to PQ on the CPU and drawn above the encoded scene
#[derive(Debug)]
pub(crate) struct HdrCursorElement {
    /// one per encoded image, so a new reference white makes the plane copy again
    id: Id,
    src: Rectangle<f64, Buffer>,
    geometry: Rectangle<i32, Physical>,
    alpha: f32,
    buffer: MemoryBuffer,
    texture: GlesTexture,
}

impl Element for HdrCursorElement {
    fn id(&self) -> &Id {
        &self.id
    }
    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }
    fn alpha(&self) -> f32 {
        self.alpha
    }
    fn kind(&self) -> Kind {
        Kind::Cursor
    }
}

impl RenderElement<GlesRenderer> for HdrCursorElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque,
            Transform::Normal,
            self.alpha,
            None,
            &[],
        )
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        Some(UnderlyingStorage::Memory(&self.buffer))
    }
}

/// why a cursor stays inside the HDR scene, where it is encoded with everything else
#[derive(Clone, Copy, Debug, PartialEq)]
enum Refusal {
    /// a solid fallback or a dmabuf has no memory to encode
    NoMemory,
    Format(Fourcc),
    /// the plane only takes an unscaled, uncropped, untransformed image
    NotOneToOne,
    Unreadable,
    Import,
}

struct Encoded {
    source: Id,
    commit: CommitCounter,
    id: Id,
    sdr_white: u16,
    buffer: MemoryBuffer,
    texture: GlesTexture,
}

#[derive(Default)]
pub(super) struct HdrCursors {
    encoded: VecDeque<Encoded>,
    route: Option<Result<(), Refusal>>,
}

impl HdrCursors {
    /// encodes the scene's leading cursor elements so they can leave it
    pub(super) fn take<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        elements: &[E],
        scale: f64,
        sdr_white: u16,
        output: &str,
    ) -> Vec<HdrCursorElement> {
        let mut cursors = elements
            .iter()
            .take_while(|element| element.kind() == Kind::Cursor)
            .peekable();
        if cursors.peek().is_none() {
            return Vec::new();
        }
        let encoded = cursors
            .map(|element| self.encode(renderer, element, scale, sdr_white))
            .collect::<Result<Vec<_>, _>>();
        let route = encoded.as_ref().map(|_| ()).map_err(|refusal| *refusal);
        if self.route != Some(route) {
            match route {
                Ok(()) => debug!(output, "HDR cursor is encoded apart from the scene"),
                Err(reason) => debug!(output, ?reason, "HDR cursor stays in the scene"),
            }
            self.route = Some(route);
        }
        encoded.unwrap_or_default()
    }

    fn encode<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        element: &E,
        scale: f64,
        sdr_white: u16,
    ) -> Result<HdrCursorElement, Refusal> {
        let geometry = element.geometry(scale.into());
        let src = element.src();
        if src.loc != Point::default()
            || src.size.w != f64::from(geometry.size.w)
            || src.size.h != f64::from(geometry.size.h)
            || element.transform() != Transform::Normal
        {
            return Err(Refusal::NotOneToOne);
        }
        let commit = element.current_commit();
        let cached = self.encoded.iter().find(|encoded| {
            encoded.source == *element.id()
                && encoded.commit == commit
                && encoded.sdr_white == sdr_white
        });
        let (id, buffer, texture) = match cached {
            Some(encoded) => (
                encoded.id.clone(),
                encoded.buffer.clone(),
                encoded.texture.clone(),
            ),
            None => {
                let storage = element
                    .underlying_storage(renderer)
                    .ok_or(Refusal::NoMemory)?;
                let buffer = encode_storage(storage, sdr_white)?;
                let texture = renderer
                    .import_memory(&buffer, Fourcc::Argb8888, buffer.size(), false)
                    .map_err(|_| Refusal::Import)?;
                if self.encoded.len() == CACHED_IMAGES {
                    self.encoded.pop_front();
                }
                let id = Id::new();
                self.encoded.push_back(Encoded {
                    source: element.id().clone(),
                    commit,
                    id: id.clone(),
                    sdr_white,
                    buffer: buffer.clone(),
                    texture: texture.clone(),
                });
                (id, buffer, texture)
            }
        };
        Ok(HdrCursorElement {
            id,
            src,
            geometry,
            alpha: element.alpha(),
            buffer,
            texture,
        })
    }
}

fn encode_storage(storage: UnderlyingStorage<'_>, sdr_white: u16) -> Result<MemoryBuffer, Refusal> {
    let opaque = |format| match format {
        Fourcc::Argb8888 => Ok(false),
        Fourcc::Xrgb8888 => Ok(true),
        format => Err(Refusal::Format(format)),
    };
    let size = |width: i32, height: i32| {
        usize::try_from(width)
            .ok()
            .zip(usize::try_from(height).ok())
            .ok_or(Refusal::Unreadable)
    };
    let (encoded, width, height) = match storage {
        UnderlyingStorage::SolidColor(_) => return Err(Refusal::NoMemory),
        UnderlyingStorage::Memory(memory) => {
            let opaque = opaque(memory.format())?;
            let (width, height) = (memory.size().w, memory.size().h);
            let stride = usize::try_from(memory.stride()).map_err(|_| Refusal::Unreadable)?;
            let encoded =
                encode_argb8888(memory, stride, size(width, height)?, opaque, sdr_white);
            (encoded, width, height)
        }
        UnderlyingStorage::Wayland(buffer) => with_buffer_contents(buffer, |pointer, length, data| {
            let format = shm_format_to_fourcc(data.format).ok_or(Refusal::Unreadable)?;
            let opaque = opaque(format)?;
            let offset = usize::try_from(data.offset)
                .ok()
                .filter(|offset| *offset <= length)
                .ok_or(Refusal::Unreadable)?;
            let stride = usize::try_from(data.stride).map_err(|_| Refusal::Unreadable)?;
            // sAFETY: Smithay maps "length" bytes at "pointer" for the callback,
            // and "offset" is within them, the encoder bounds every row by the slice
            #[expect(
                unsafe_code,
                reason = "Smithay exposes SHM contents only as a raw pointer, the invariant is stated above"
            )]
            let pixels = unsafe { std::slice::from_raw_parts(pointer.add(offset), length - offset) };
            let size = size(data.width, data.height)?;
            Ok((
                encode_argb8888(pixels, stride, size, opaque, sdr_white),
                data.width,
                data.height,
            ))
        })
        .map_err(|_| Refusal::Unreadable)??,
    };
    let encoded = encoded.ok_or(Refusal::Unreadable)?;
    Ok(MemoryBuffer::from_slice(
        &encoded,
        Fourcc::Argb8888,
        (width, height),
    ))
}
