use smithay::reexports::input::{AccelConfig, AccelProfile, AccelType, DeviceConfigResult};
use sweets_config::InputSettings;
use tracing::{debug, warn};

use super::{NativeInputDevice, snapshot::libinput_profile};

impl NativeInputDevice {
    pub(super) fn apply_profile(&mut self, settings: &InputSettings) {
        let available = self.device.config_accel_profiles();
        let configured = settings.accel_profile().map(libinput_profile);
        let requested = configured.or_else(|| self.device.config_accel_default_profile());
        let target = requested.filter(|profile| available.contains(profile));
        let target = target.or_else(|| self.device.config_accel_default_profile());
        if requested != target || target.is_none() {
            self.unsupported_if_configured("accel_profile", configured);
        } else {
            self.supported_settings.push("accel_profile");
        }
        for (field, curve) in [
            ("accel_curve", settings.accel_curve()),
            ("scroll_curve", settings.scroll_curve()),
        ] {
            if available.contains(&AccelProfile::Custom) {
                self.supported_settings.push(field);
            } else {
                self.unsupported_if_configured(field, curve);
            }
        }
        let Some(target) = target else { return };
        let custom = target == AccelProfile::Custom;
        let curves = if custom {
            [settings.accel_curve(), settings.scroll_curve()]
        } else {
            [None, None]
        };
        if !custom && self.device.config_accel_profile() == Some(target) {
            self.curves = [None, None];
            return;
        }
        let Some(config) = AccelConfig::new(target) else {
            self.warnings.push(
                "accel_profile: could not allocate libinput acceleration configuration".to_owned(),
            );
            warn!(
                id = self.id,
                "could not allocate native acceleration configuration; preserving the previous value"
            );
            return;
        };
        for ((field, kind), curve) in [
            ("accel_curve", AccelType::Motion),
            ("scroll_curve", AccelType::Scroll),
        ]
        .into_iter()
        .zip(&curves)
        {
            if let Some(curve) = curve {
                let points = curve.points().collect::<Vec<_>>();
                if !self.acceleration_result(field, config.set_points(kind, curve.step(), &points))
                {
                    return;
                }
            }
        }
        // applying a fresh custom config resets omitted curves even when the profile is unchanged
        if self.acceleration_result("accel_profile", self.device.config_accel_apply(config)) {
            self.curves = curves;
        }
    }

    fn acceleration_result(&mut self, property: &'static str, result: DeviceConfigResult) -> bool {
        match result {
            Ok(()) => true,
            Err(smithay::reexports::input::DeviceConfigError::Unsupported) => {
                self.unsupported_settings.push(property);
                debug!(
                    id = self.id,
                    property, "native acceleration setting is unsupported by this device"
                );
                false
            }
            Err(error) => {
                self.warnings.push(format!(
                    "{property}: libinput rejected the validated acceleration configuration"
                ));
                warn!(
                    id = self.id,
                    property,
                    ?error,
                    "failed to apply native acceleration configuration; preserving the previous value"
                );
                false
            }
        }
    }
}
