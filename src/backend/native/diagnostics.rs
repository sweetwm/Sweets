use sweets_ipc::{GraphicsInfo, MAX_SYSTEM_INFO_GPUS};

use super::{NativeBackend, device::NativeDrmDevice};

impl NativeBackend {
    pub(crate) fn graphics_info(&self) -> (Vec<GraphicsInfo>, bool) {
        let mut devices: Vec<_> = self.devices.values().collect();
        devices.sort_by_key(|device| device.path());
        let truncated = devices.len() > MAX_SYSTEM_INFO_GPUS;
        (
            devices
                .into_iter()
                .take(MAX_SYSTEM_INFO_GPUS)
                .map(NativeDrmDevice::graphics_info)
                .collect(),
            truncated,
        )
    }
}
