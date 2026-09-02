//! `xdg-toplevel-icon-v1` state for one managed XDG toplevel

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use smithay::{
    reexports::wayland_server::{
        Resource, backend::ObjectId, protocol::wl_buffer::WlBuffer, protocol::wl_shm,
        protocol::wl_surface::WlSurface,
    },
    wayland::{
        compositor::with_states,
        shm::{BufferData, with_buffer_contents},
        xdg_toplevel_icon::ToplevelIconCachedState,
    },
};
use tracing::debug;

const MAX_ICON_BUFFERS: usize = 16;
/// Bytes of retained icon pixels one window may own
const MAX_ICON_PIXEL_BYTES: usize = 256 * 1024;
const BYTES_PER_PIXEL: usize = 4;

/// Identifies one resolved icon, so an observation can tell two icons apart
/// without hashing their pixels every turn
static ICON_REVISION: AtomicU64 = AtomicU64::new(0);

/// One managed toplevel's committed icon
#[derive(Clone, Debug)]
pub(crate) struct ViewIcon(Arc<ViewIconData>);

#[derive(Debug, Eq, PartialEq)]
struct ViewIconData {
    revision: u64,
    name: Option<String>,
    buffers: Vec<ViewIconBuffer>,
}

/// Two icons are the same icon when they hold the same name and the same
/// pixels. The revision is deliberately outside that comparison: it identifies a
/// resolution, and a source that re-resolves identical content must be able to
/// discard the new value and keep the revision an observer already saw
impl PartialEq for ViewIcon {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || (self.0.name == other.0.name && self.0.buffers == other.0.buffers)
    }
}

impl Eq for ViewIcon {}

impl ViewIcon {
    /// Builds an icon from buffers a source has already admitted through an
    /// [`IconBudget`]. An icon with neither a name nor a buffer is absent
    pub(crate) fn from_buffers(name: Option<String>, buffers: Vec<ViewIconBuffer>) -> Option<Self> {
        (name.is_some() || !buffers.is_empty()).then(|| {
            Self(Arc::new(ViewIconData {
                revision: ICON_REVISION.fetch_add(1, Ordering::Relaxed),
                name,
                buffers,
            }))
        })
    }

    /// Identifies this resolution. Two icons whose published descriptors match
    /// can still hold different pixels — a themed name a toolkit rasterizes to
    /// the same sizes is the ordinary case — and the pixels are fetchable, so an
    /// observation compares this rather than the descriptors
    pub(crate) fn revision(&self) -> u64 {
        self.0.revision
    }

    /// Themed icon name to resolve through the XDG icon theme specification
    pub(crate) fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    pub(crate) fn buffers(&self) -> &[ViewIconBuffer] {
        &self.0.buffers
    }
}

/// One square icon buffer the client declared
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ViewIconBuffer {
    size: i32,
    scale: i32,
    pixels: ViewIconPixels,
}

impl ViewIconBuffer {
    pub(crate) const fn new(size: i32, scale: i32, pixels: ViewIconPixels) -> Self {
        Self {
            size,
            scale,
            pixels,
        }
    }

    /// Edge length of the square buffer in pixels
    pub(crate) const fn size(&self) -> i32 {
        self.size
    }

    /// Buffer scale the client declared for that pixel data
    pub(crate) const fn scale(&self) -> i32 {
        self.scale
    }

    pub(crate) const fn pixels(&self) -> &ViewIconPixels {
        &self.pixels
    }
}

/// Whether a declared buffer's pixels can be handed to a consumer
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ViewIconPixels {
    /// `size * size * 4` bytes, row-major, R, G, B, premultiplied A
    Retained(Arc<[u8]>),
    /// Larger than one response frame carries, or past this window's budget
    TooLarge,
    /// A shm format or layout this compositor does not convert
    Unsupported,
}

/// The retention policy both icon sources share
pub(crate) struct IconBudget {
    remaining: usize,
}

/// What an [`IconBudget`] decided about one square image
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IconAdmission {
    /// The bytes are reserved; the source may convert this image
    Convert,
    /// Wider than one response frame carries
    Oversized,
    /// Past this window's retained-pixel budget
    OverBudget,
}

impl IconBudget {
    /// Buffers one window may declare, whether or not their pixels are retained
    pub(crate) const MAX_BUFFERS: usize = MAX_ICON_BUFFERS;

    pub(crate) const fn new() -> Self {
        Self {
            remaining: MAX_ICON_PIXEL_BYTES,
        }
    }

    /// Reserves one square RGBA image's pixels
    pub(crate) fn admit(&mut self, edge: i32) -> IconAdmission {
        if edge <= 0 || edge > sweets_ipc::MAX_WINDOW_ICON_PIXEL_EDGE {
            return IconAdmission::Oversized;
        }
        let bytes = (edge as usize)
            .saturating_mul(edge as usize)
            .saturating_mul(BYTES_PER_PIXEL);
        match self.remaining.checked_sub(bytes) {
            Some(remaining) => {
                self.remaining = remaining;
                IconAdmission::Convert
            }
            None => IconAdmission::OverBudget,
        }
    }
}

#[derive(Eq, PartialEq)]
struct IconSource {
    name: Option<String>,
    buffers: Vec<ObjectId>,
}

#[derive(Default)]
pub(in crate::shell) struct ToplevelIcon {
    source: Option<IconSource>,
    resolved: Option<ViewIcon>,
}

impl ToplevelIcon {
    /// Re-reads the committed icon, copying pixel data only when the client
    /// actually changed the icon
    pub(in crate::shell) fn refresh(&mut self, surface: &WlSurface) {
        let (source, buffers) = with_states(surface, |states| {
            let mut cached = states.cached_state.get::<ToplevelIconCachedState>();
            let current = cached.current();
            let name = current.icon_name().map(str::to_owned);
            let buffers = current.buffers().to_vec();
            let source = IconSource {
                name: name.clone(),
                buffers: buffers.iter().map(|(buffer, _)| buffer.id()).collect(),
            };
            (source, buffers)
        });

        if self.source.as_ref() == Some(&source) {
            return;
        }
        self.resolved = resolve(source.name.clone(), &buffers, surface);
        self.source = Some(source);
    }

    pub(in crate::shell) fn get(&self) -> Option<&ViewIcon> {
        self.resolved.as_ref()
    }
}

/// An icon carrying neither a name nor a usable buffer resets the window to its
/// default icon, which the protocol treats exactly like a null icon
fn resolve(
    name: Option<String>,
    buffers: &[(WlBuffer, i32)],
    surface: &WlSurface,
) -> Option<ViewIcon> {
    if buffers.len() > MAX_ICON_BUFFERS {
        debug!(
            surface = ?surface.id(),
            declared = buffers.len(),
            retained = MAX_ICON_BUFFERS,
            "bounded the toplevel icon buffers retained for one window"
        );
    }
    let mut budget = IconBudget::new();
    let buffers = buffers
        .iter()
        .take(IconBudget::MAX_BUFFERS)
        .filter_map(|(buffer, scale)| {
            let (size, pixels) = read_buffer(buffer, &mut budget, surface)?;
            (size > 0 && *scale > 0).then_some(ViewIconBuffer {
                size,
                scale: *scale,
                pixels,
            })
        })
        .collect::<Vec<_>>();
    ViewIcon::from_buffers(name, buffers)
}

/// Reads one committed buffer's edge length and, when it is small enough and in
/// a convertible format, a copy of its pixels
fn read_buffer(
    buffer: &WlBuffer,
    budget: &mut IconBudget,
    surface: &WlSurface,
) -> Option<(i32, ViewIconPixels)> {
    with_buffer_contents(buffer, |pointer, length, data| {
        // Smithay rejects a non-square or non-shm buffer at `add_buffer`, so the
        // committed width is the icon's edge length
        let size = data.width;
        let Some(opaque) = alpha_policy(data.format) else {
            debug!(
                surface = ?surface.id(),
                format = ?data.format,
                "declined to retain a toplevel icon buffer in an unconvertible format"
            );
            return (size, ViewIconPixels::Unsupported);
        };
        match budget.admit(size) {
            IconAdmission::Oversized => {
                debug!(
                    surface = ?surface.id(),
                    size,
                    limit = sweets_ipc::MAX_WINDOW_ICON_PIXEL_EDGE,
                    "declined to retain an oversized toplevel icon buffer"
                );
                return (size, ViewIconPixels::TooLarge);
            }
            IconAdmission::OverBudget => {
                debug!(
                    surface = ?surface.id(),
                    size,
                    "declined to retain a toplevel icon buffer past this window's pixel budget"
                );
                return (size, ViewIconPixels::TooLarge);
            }
            IconAdmission::Convert => {}
        }
        let Some(pixels) = copy_rgba(pointer, length, data, opaque) else {
            debug!(
                surface = ?surface.id(),
                size,
                stride = data.stride,
                "declined to retain a toplevel icon buffer with an inconsistent layout"
            );
            return (size, ViewIconPixels::Unsupported);
        };
        (size, ViewIconPixels::Retained(pixels))
    })
    .ok()
}

/// Reports whether a supported shm format carries alpha, or `None` when this
/// compositor does not convert it
const fn alpha_policy(format: wl_shm::Format) -> Option<bool> {
    match format {
        wl_shm::Format::Argb8888 => Some(false),
        wl_shm::Format::Xrgb8888 => Some(true),
        _ => None,
    }
}

/// Copies one shm buffer into tightly packed R, G, B, A rows
#[allow(unsafe_code)]
fn copy_rgba(
    pointer: *const u8,
    length: usize,
    data: BufferData,
    opaque: bool,
) -> Option<Arc<[u8]>> {
    let width = usize::try_from(data.width).ok()?;
    let height = usize::try_from(data.height).ok()?;
    let stride = usize::try_from(data.stride).ok()?;
    let offset = usize::try_from(data.offset).ok()?;
    let row_bytes = width.checked_mul(BYTES_PER_PIXEL)?;
    if width != height || row_bytes == 0 || stride < row_bytes {
        return None;
    }
    let required = offset.checked_add(stride.checked_mul(height)?)?;
    if required > length {
        return None;
    }
    let mut pixels = vec![0_u8; row_bytes.checked_mul(height)?];
    for row in 0..height {
        // SAFETY: Smithay grants read access to this SHM mapping for the
        // callback's lifetime. The bounds check above proves that every row
        // starting at `offset + row * stride` holds `row_bytes` within `length`
        let source =
            unsafe { std::slice::from_raw_parts(pointer.add(offset + row * stride), row_bytes) };
        let target = &mut pixels[row * row_bytes..][..row_bytes];
        for (source, target) in source
            .chunks_exact(BYTES_PER_PIXEL)
            .zip(target.chunks_exact_mut(BYTES_PER_PIXEL))
        {
            target[0] = source[2];
            target[1] = source[1];
            target[2] = source[0];
            target[3] = if opaque { u8::MAX } else { source[3] };
        }
    }
    Some(pixels.into())
}

#[cfg(test)]
impl ViewIconBuffer {
    pub(crate) fn for_test(size: i32, scale: i32, pixels: ViewIconPixels) -> Self {
        Self {
            size,
            scale,
            pixels,
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::{reexports::wayland_server::protocol::wl_shm, wayland::shm::BufferData};

    use super::copy_rgba;

    fn buffer_data(width: i32, stride: i32, format: wl_shm::Format) -> BufferData {
        BufferData {
            offset: 0,
            width,
            height: width,
            stride,
            format,
        }
    }

    #[test]
    fn shm_rows_convert_to_packed_rgba_across_stride_padding_and_opacity() {
        // Two rows of two little-endian B, G, R, A pixels, padded to 12 bytes
        let source: [u8; 24] = [
            0x10, 0x20, 0x30, 0x40, 0x11, 0x21, 0x31, 0x41, 0xFF, 0xFF, 0xFF, 0xFF, //
            0x12, 0x22, 0x32, 0x42, 0x13, 0x23, 0x33, 0x43, 0xFF, 0xFF, 0xFF, 0xFF,
        ];
        let alpha = copy_rgba(
            source.as_ptr(),
            source.len(),
            buffer_data(2, 12, wl_shm::Format::Argb8888),
            false,
        )
        .unwrap_or_else(|| panic!("a consistent layout must convert"));
        assert_eq!(
            alpha.as_ref(),
            [
                0x30, 0x20, 0x10, 0x40, 0x31, 0x21, 0x11, 0x41, //
                0x32, 0x22, 0x12, 0x42, 0x33, 0x23, 0x13, 0x43,
            ]
        );

        let opaque = copy_rgba(
            source.as_ptr(),
            source.len(),
            buffer_data(2, 12, wl_shm::Format::Xrgb8888),
            true,
        )
        .unwrap_or_else(|| panic!("a consistent layout must convert"));
        assert!(opaque.chunks_exact(4).all(|pixel| pixel[3] == u8::MAX));
    }

    #[test]
    fn an_inconsistent_shm_layout_is_refused_rather_than_read() {
        let source = [0_u8; 16];
        // A mapping one row short of what the declared stride requires
        assert!(
            copy_rgba(
                source.as_ptr(),
                source.len(),
                buffer_data(2, 8, wl_shm::Format::Argb8888),
                false,
            )
            .is_some()
        );
        assert!(
            copy_rgba(
                source.as_ptr(),
                source.len() - 1,
                buffer_data(2, 8, wl_shm::Format::Argb8888),
                false,
            )
            .is_none()
        );
        // A stride narrower than one row of pixels
        assert!(
            copy_rgba(
                source.as_ptr(),
                source.len(),
                buffer_data(2, 4, wl_shm::Format::Argb8888),
                false,
            )
            .is_none()
        );
    }
}
