use super::AccelCurve;
use super::value::{
    AccelProfile, AccelSpeed, ClickMethod, InputEnabled, ScrollButton, ScrollFactor, ScrollMethod,
    TapButtonMap,
};

/// one field list drives the struct, its accessors and overlay, so a new
/// setting cannot be left out of the overlay
macro_rules! input_settings {
    ($($field:ident, $setter:ident: $type:ty;)*) => {
        /// optional settings overlaid by matching input rules
        #[derive(Clone, Debug, Default, Eq, PartialEq)]
        pub struct InputSettings {
            $($field: Option<$type>,)*
        }

        impl InputSettings {
            $(
                pub fn $field(&self) -> Option<$type> {
                    self.$field.as_ref().cloned()
                }

                pub(crate) fn $setter(&mut self, value: $type) {
                    self.$field = Some(value);
                }
            )*

            pub(crate) fn overlay(&mut self, overlay: &Self) {
                $(
                    if overlay.$field.is_some() {
                        self.$field = overlay.$field.as_ref().cloned();
                    }
                )*
            }
        }
    };
}

input_settings! {
    enabled, set_enabled: InputEnabled;
    tap, set_tap: bool;
    tap_drag, set_tap_drag: bool;
    tap_drag_lock, set_tap_drag_lock: bool;
    tap_button_map, set_tap_button_map: TapButtonMap;
    natural_scroll, set_natural_scroll: bool;
    left_handed, set_left_handed: bool;
    middle_emulation, set_middle_emulation: bool;
    disable_while_typing, set_disable_while_typing: bool;
    disable_while_trackpointing, set_disable_while_trackpointing: bool;
    accel_speed, set_accel_speed: AccelSpeed;
    accel_profile, set_accel_profile: AccelProfile;
    accel_curve, set_accel_curve: AccelCurve;
    scroll_curve, set_scroll_curve: AccelCurve;
    click_method, set_click_method: ClickMethod;
    scroll_method, set_scroll_method: ScrollMethod;
    scroll_button, set_scroll_button: ScrollButton;
    scroll_button_lock, set_scroll_button_lock: bool;
    scroll_factor, set_scroll_factor: ScrollFactor;
}

impl InputSettings {
    /// names a set field that only a touchpad can honour
    pub(crate) fn touchpad_only_field(&self) -> Option<&'static str> {
        [
            (self.tap.is_some(), "tap"),
            (self.tap_drag.is_some(), "tap_drag"),
            (self.tap_drag_lock.is_some(), "tap_drag_lock"),
            (self.tap_button_map.is_some(), "tap_button_map"),
            (self.click_method.is_some(), "click_method"),
            (
                self.disable_while_trackpointing.is_some(),
                "disable_while_trackpointing",
            ),
            (
                self.scroll_method.is_some_and(ScrollMethod::needs_touchpad),
                "scroll_method",
            ),
        ]
        .into_iter()
        .find_map(|(set, name)| set.then_some(name))
    }
}
