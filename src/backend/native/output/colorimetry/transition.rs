use std::io;

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::control::{
        AtomicCommitFlags, Device as ControlDevice, atomic::AtomicModeReq, connector, crtc,
        property,
    },
};
use tracing::{debug, warn};

use crate::color::HdrCapability;

pub(in crate::backend::native) struct PreviousColor {
    connector: connector::Handle,
    values: Vec<(property::Handle, u64)>,
    metadata: Option<(property::Handle, [u8; 32])>,
    gamma: Option<(crtc::Handle, Vec<u16>)>,
}

impl PreviousColor {
    pub(in crate::backend::native) fn capture(
        device: &DrmDevice,
        connector: connector::Handle,
        crtc: crtc::Handle,
        output: &str,
    ) -> io::Result<Self> {
        let properties = super::probe(device, connector, output)?;
        let mut values = Vec::new();
        let mut metadata = None;
        for item in properties
            .metadata
            .iter()
            .chain(properties.colorspace.iter())
        {
            if properties
                .metadata
                .as_ref()
                .is_some_and(|p| p.handle == item.handle)
                && item.current != 0
            {
                let bytes = device.get_property_blob(item.current)?;
                let bytes = bytes.try_into().map_err(|_| {
                    io::Error::other("previous HDR metadata has an unsupported size")
                })?;
                metadata = Some((item.handle, bytes));
            } else {
                values.push((item.handle, item.current));
            }
        }
        if let Some((handle, current, _, true)) = properties.bpc {
            values.push((handle, current));
        }
        let size = device.get_crtc(crtc)?.gamma_length() as usize;
        let gamma = if size == 0 {
            None
        } else {
            let mut ramp = vec![0; size * 3];
            let (red, rest) = ramp.split_at_mut(size);
            let (green, blue) = rest.split_at_mut(size);
            device.get_gamma(crtc, red, green, blue)?;
            Some((crtc, ramp))
        };
        Ok(Self {
            connector,
            values,
            metadata,
            gamma,
        })
    }

    pub(in crate::backend::native) fn restore(
        &self,
        device: &DrmDevice,
        output: &str,
    ) -> io::Result<()> {
        let result = (|| {
            let blob = self
                .metadata
                .as_ref()
                .map(|(_, bytes)| device.create_property_blob(bytes))
                .transpose()?;
            let mut req = AtomicModeReq::new();
            for (handle, value) in &self.values {
                req.add_raw_property(self.connector.into(), *handle, *value);
            }
            if let (Some((handle, _)), Some(blob)) = (&self.metadata, &blob) {
                req.add_raw_property(self.connector.into(), *handle, (*blob).into());
            }
            let result = device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, req);
            if let Some(blob) = blob {
                destroy(device, blob, output);
            }
            result
        })();
        // restore gamma even when the connector rollback fails
        let gamma = self
            .gamma
            .as_ref()
            .map(|(crtc, ramp)| {
                let size = ramp.len() / 3;
                let (red, rest) = ramp.split_at(size);
                let (green, blue) = rest.split_at(size);
                device.set_gamma(*crtc, red, green, blue)
            })
            .transpose();
        result.and(gamma.map(|_| ()))
    }
}

/// scanout must be disabled by a successful blocking clear before this call
pub(in crate::backend::native) fn apply_hdr(
    device: &DrmDevice,
    connector: connector::Handle,
    crtc: crtc::Handle,
    output: &str,
    capability: &HdrCapability,
) -> io::Result<()> {
    let properties = super::probe(device, connector, output)?;
    let metadata = properties
        .metadata
        .as_ref()
        .ok_or_else(|| io::Error::other("HDR metadata property disappeared"))?;
    let colorspace = properties
        .colorspace
        .as_ref()
        .ok_or_else(|| io::Error::other("Colorspace property disappeared"))?;
    let hdr = properties
        .hdr_colorspace
        .ok_or_else(|| io::Error::other("BT2020_RGB enum disappeared"))?;
    let bytes = super::metadata::serialize(capability);
    let same = metadata.current != 0 && device.get_property_blob(metadata.current)? == bytes;
    let blob = if same {
        None
    } else {
        Some(device.create_property_blob(&bytes)?)
    };
    let mut req = AtomicModeReq::new();
    let mut changed = false;
    if let Some(blob) = &blob {
        req.add_raw_property(connector.into(), metadata.handle, (*blob).into());
        changed = true;
    }
    if colorspace.current != hdr {
        req.add_raw_property(connector.into(), colorspace.handle, hdr);
        changed = true;
    }
    if let Some((handle, current, max, writable)) = properties.bpc {
        if max < 10 || (current < 10 && !writable) {
            if let Some(blob) = blob {
                destroy(device, blob, output);
            }
            return Err(io::Error::other("max bpc cannot admit a 10-bit link limit"));
        }
        if current < 10 {
            req.add_raw_property(connector.into(), handle, max);
            changed = true;
        }
    }
    let result = if changed {
        device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, req)
    } else {
        Ok(())
    };
    if let Some(blob) = blob {
        destroy(device, blob, output);
    }
    result?;
    neutral_gamma(device, crtc)?;
    debug!(output,metadata=?bytes,"applied HDR connector signalling with scanout disabled");
    Ok(())
}

fn neutral_gamma(device: &DrmDevice, crtc: crtc::Handle) -> io::Result<()> {
    let size = device.get_crtc(crtc)?.gamma_length() as usize;
    if size == 0 {
        return Ok(());
    }
    let ramp = super::super::super::device::identity_gamma(size);
    let (red, rest) = ramp.split_at(size);
    let (green, blue) = rest.split_at(size);
    device.set_gamma(crtc, red, green, blue)
}

fn destroy(device: &DrmDevice, blob: property::Value<'static>, output: &str) {
    if let Err(error) = device.destroy_property_blob(blob.into()) {
        warn!(output,%error,"failed to release HDR metadata blob reference");
    }
}
