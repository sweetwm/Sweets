use super::{NativeOutput, ScanoutError, colorimetry};
use smithay::backend::drm::DrmDevice;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ColorSignal {
    Sdr,
    Hdr,
}

impl NativeOutput {
    pub(in crate::backend::native) fn hdr_configured(&self) -> bool {
        self.hdr.is_some()
    }

    pub(in crate::backend::native) fn hdr_active(&self) -> bool {
        self.color_signal == ColorSignal::Hdr
    }
    pub(in crate::backend::native) fn sdr_brightness(&self) -> sweets_config::SdrBrightness {
        self.sdr_brightness
    }

    pub(in crate::backend::native) fn suspend_color(
        &mut self,
        device: &DrmDevice,
    ) -> Result<(), ScanoutError> {
        if !self.hdr_active() {
            return Ok(());
        }
        self.compositor
            .clear()
            .map_err(|error| ScanoutError::Hdr(Box::new(error)))?;
        self.page_flip.clear();
        self.redraw_pending = self.powered;
        self.resume_requires_frame_discard = false;
        colorimetry::write_sdr(device, self.connector, &self.name)
            .map_err(|error| ScanoutError::Hdr(Box::new(error)))?;
        self.color_signal = ColorSignal::Sdr;
        tracing::info!(output=self.name,format=?self.compositor.format(),"cleared native HDR signalling");
        Ok(())
    }

    pub(in crate::backend::native) fn restore_color(
        &mut self,
        device: &DrmDevice,
        capability: Option<crate::color::HdrCapability>,
    ) -> Result<(), ScanoutError> {
        if self.hdr.is_none() {
            self.restore_sdr(device);
            return Ok(());
        }
        self.compositor.clear().map_err(ScanoutError::Power)?;
        self.page_flip.clear();
        self.resume_requires_frame_discard = false;
        let capability = capability.ok_or_else(|| {
            ScanoutError::Hdr(Box::new(std::io::Error::other(
                "HDR capability unavailable after seat resume",
            )))
        })?;
        let result = colorimetry::transition::apply_hdr(
            device,
            self.connector,
            self.crtc,
            &self.name,
            &capability,
        )
        .map_err(|error| ScanoutError::Hdr(Box::new(error)));
        match result {
            Ok(()) => {
                self.color_signal = ColorSignal::Hdr;
                self.hdr_capability = Some(capability);
                Ok(())
            }
            Err(error) => {
                match colorimetry::write_sdr(device, self.connector, &self.name) {
                    Ok(()) => self.color_signal = ColorSignal::Sdr,
                    Err(rollback) => {
                        tracing::warn!(output=self.name,%rollback,"failed to restore SDR after HDR resume failure")
                    }
                }
                Err(error)
            }
        }
    }
}
