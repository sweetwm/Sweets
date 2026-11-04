use std::ops::Range;

use smithay::{
    backend::allocator::{Buffer as AllocatorBuffer, dmabuf::Dmabuf},
    reexports::wayland_server::{
        Resource,
        protocol::{wl_buffer::WlBuffer, wl_shm},
    },
    utils::{Physical, Size},
    wayland::{
        dmabuf::get_dmabuf,
        shm::{BufferData, with_buffer_contents, with_buffer_contents_mut},
    },
};

use super::{CAPTURE_BYTES_PER_PIXEL, CaptureDmaConfig, CaptureError, CaptureTarget};

pub(crate) enum CaptureBuffer {
    Shm(WlBuffer),
    Dmabuf { resource: WlBuffer, buffer: Dmabuf },
}

impl CaptureBuffer {
    pub(crate) fn from_resource(
        resource: WlBuffer,
        target: &CaptureTarget,
        dma: Option<&CaptureDmaConfig>,
    ) -> Result<Self, CaptureError> {
        if let Ok(buffer) = get_dmabuf(&resource.clone()) {
            let dma = dma.ok_or(CaptureError::UnsupportedBuffer)?;
            let expected = (target.buffer_size.w, target.buffer_size.h).into();
            if buffer.size() != expected || !dma.accepts(target.fourcc(), buffer.format()) {
                return Err(CaptureError::InvalidBuffer);
            }
            return Ok(Self::Dmabuf {
                resource,
                buffer: buffer.clone(),
            });
        }

        with_buffer_contents(&resource, |_, length, data| {
            validate_shm_layout(target.buffer_size, target.shm_format(), length, data)
        })
        .map_err(|_| CaptureError::UnsupportedBuffer)??;
        Ok(Self::Shm(resource))
    }

    pub(crate) fn dmabuf(&self) -> Option<Dmabuf> {
        match self {
            Self::Shm(_) => None,
            Self::Dmabuf { buffer, .. } => Some(buffer.clone()),
        }
    }

    pub(crate) fn write_shm(
        &self,
        target: &CaptureTarget,
        pixels: &[u8],
        range: Range<usize>,
    ) -> Result<(), CaptureError> {
        let Self::Shm(resource) = self else {
            return Ok(());
        };
        let size = target.buffer_size;
        with_buffer_contents_mut(resource, |pointer, length, data| {
            validate_shm_layout(size, target.shm_format(), length, data)?;
            let row_bytes = row_bytes(size)?;
            if row_bytes == 0 {
                return Err(CaptureError::InvalidBuffer);
            }
            let height = usize::try_from(size.h).map_err(|_| CaptureError::InvalidBuffer)?;
            let source_len = row_bytes
                .checked_mul(height)
                .ok_or(CaptureError::BufferTooLarge)?;
            if pixels.len() < source_len {
                return Err(CaptureError::InvalidBuffer);
            }
            let offset = usize::try_from(data.offset).map_err(|_| CaptureError::InvalidBuffer)?;
            if range.end > source_len {
                return Err(CaptureError::InvalidBuffer);
            }
            let destination_start = offset
                .checked_add(range.start)
                .ok_or(CaptureError::BufferTooLarge)?;
            let pixels = pixels.get(range).ok_or(CaptureError::InvalidBuffer)?;
            // Large memcpy calls make the first GPU-mapped read much slower
            // on some drivers. Keep row-sized transfers within each chunk.
            let mut written = 0;
            for row in pixels.chunks(row_bytes) {
                // SAFETY: tightly packed stride and the checked range prove
                // both bounds. The renderer mapping is separate from SHM;
                // Smithay guards client SIGBUS for this callback's lifetime.
                #[expect(
                    unsafe_code,
                    reason = "writing Smithay's raw SHM mapping requires a pointer copy"
                )]
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        row.as_ptr(),
                        pointer.add(destination_start + written),
                        row.len(),
                    );
                }
                written += row.len();
            }
            Ok(())
        })
        .map_err(|_| CaptureError::UnsupportedBuffer)?
    }

    fn resource(&self) -> &WlBuffer {
        match self {
            Self::Shm(resource) | Self::Dmabuf { resource, .. } => resource,
        }
    }
}

impl Drop for CaptureBuffer {
    fn drop(&mut self) {
        if self.resource().is_alive() {
            self.resource().release();
        }
    }
}

fn validate_shm_layout(
    size: Size<i32, Physical>,
    format: wl_shm::Format,
    length: usize,
    data: BufferData,
) -> Result<(), CaptureError> {
    if data.format != format || data.width != size.w || data.height != size.h {
        return Err(CaptureError::InvalidBuffer);
    }
    let row_bytes = row_bytes(size)?;
    let stride = usize::try_from(data.stride).map_err(|_| CaptureError::InvalidBuffer)?;
    if stride != row_bytes {
        return Err(CaptureError::InvalidBuffer);
    }
    let offset = usize::try_from(data.offset).map_err(|_| CaptureError::InvalidBuffer)?;
    let height = usize::try_from(size.h).map_err(|_| CaptureError::InvalidBuffer)?;
    let required = offset
        .checked_add(
            stride
                .checked_mul(height)
                .ok_or(CaptureError::BufferTooLarge)?,
        )
        .ok_or(CaptureError::BufferTooLarge)?;
    if required > length {
        return Err(CaptureError::InvalidBuffer);
    }
    Ok(())
}

fn row_bytes(size: Size<i32, Physical>) -> Result<usize, CaptureError> {
    usize::try_from(size.w)
        .map_err(|_| CaptureError::InvalidBuffer)?
        .checked_mul(CAPTURE_BYTES_PER_PIXEL as usize)
        .ok_or(CaptureError::BufferTooLarge)
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Physical, Size};

    use super::validate_shm_layout;
    use crate::capture::{CaptureError, target::capture_byte_len};

    #[test]
    fn capture_size_and_shm_layout_are_bounded_exactly() {
        let size: Size<i32, Physical> = (3840, 2160).into();
        assert_eq!(capture_byte_len(size), Ok(33_177_600));
        assert_eq!(
            validate_shm_layout(
                size,
                smithay::reexports::wayland_server::protocol::wl_shm::Format::Xrgb8888,
                33_177_600,
                smithay::wayland::shm::BufferData {
                    offset: 0,
                    width: 3840,
                    height: 2160,
                    stride: 15_360,
                    format: smithay::reexports::wayland_server::protocol::wl_shm::Format::Xrgb8888,
                },
            ),
            Ok(())
        );
        assert_eq!(
            capture_byte_len((16_384, 16_384).into()),
            Err(CaptureError::BufferTooLarge)
        );
    }
}
