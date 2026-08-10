use smithay::xwayland::{X11Surface, xwm::WmWindowType};

use crate::desktop::WindowSizeHints;

pub(super) const X11_METADATA_BYTE_LIMIT: usize = 512;

pub(in crate::shell) struct X11Metadata {
    pub(in crate::shell) title: Option<String>,
    pub(in crate::shell) class: Option<String>,
    pub(in crate::shell) instance: Option<String>,
    pub(in crate::shell) pid: Option<u32>,
    pub(in crate::shell) startup_id: Option<String>,
    pub(in crate::shell) window_type: Option<WmWindowType>,
}

impl X11Metadata {
    pub(in crate::shell) fn capture(surface: &X11Surface) -> Self {
        Self {
            title: bounded_string(surface.title()),
            class: bounded_string(surface.class()),
            instance: bounded_string(surface.instance()),
            pid: surface.pid(),
            startup_id: surface.startup_id().and_then(bounded_string),
            window_type: surface.window_type(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct X11Properties {
    pub(crate) fullscreen: bool,
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
    pub(crate) stacking: crate::desktop::StackingClass,
    pub(crate) focus_intent: super::X11FocusIntent,
    pub(super) floating: bool,
    pub(super) borderless: bool,
    pub(crate) urgent: bool,
    pub(super) initial_size: (i32, i32),
    pub(super) size_hints: WindowSizeHints,
}

impl X11Properties {
    pub(super) fn capture(surface: &X11Surface) -> Self {
        let size_hints = size_hints(surface);
        let geometry = surface.geometry();
        Self {
            fullscreen: surface.is_fullscreen(),
            maximized: surface.is_maximized(),
            minimized: surface.is_hidden(),
            stacking: if surface.is_above() {
                crate::desktop::StackingClass::Above
            } else if surface.is_below() {
                crate::desktop::StackingClass::Below
            } else {
                crate::desktop::StackingClass::Normal
            },
            focus_intent: super::X11FocusIntent::from_icccm(
                surface.input_model(),
                surface.window_type(),
            ),
            floating: surface.is_transient_for().is_some()
                || surface.is_modal()
                || size_hints.has_fixed_axis()
                || surface
                    .window_type()
                    .is_some_and(|kind| kind != WmWindowType::Normal),
            // Smithay reports true when Motif asks the WM not to draw decorations.
            borderless: surface.is_decorated(),
            urgent: surface.hints().is_some_and(|hints| hints.urgent)
                || surface.demands_attention(),
            initial_size: (geometry.size.w.max(1), geometry.size.h.max(1)),
            size_hints,
        }
    }
}

pub(super) fn size_hints(surface: &X11Surface) -> WindowSizeHints {
    let raw = surface.size_hints();
    WindowSizeHints {
        minimum: surface.min_size().map(|size| (size.w, size.h)),
        maximum: surface.max_size().map(|size| (size.w, size.h)),
        base: surface.base_size().map(|size| (size.w, size.h)),
        increment: raw.and_then(|hints| hints.size_increment),
        aspect: raw
            .and_then(|hints| hints.aspect)
            .map(|(minimum, maximum)| {
                (
                    (minimum.numerator, minimum.denominator),
                    (maximum.numerator, maximum.denominator),
                )
            }),
    }
}

pub(in crate::shell) fn bounded_string(value: String) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    if value.len() <= X11_METADATA_BYTE_LIMIT {
        return Some(value);
    }
    let mut end = X11_METADATA_BYTE_LIMIT;
    while !value.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    Some(value[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use crate::desktop::WindowSizeHints;

    use super::{X11_METADATA_BYTE_LIMIT, bounded_string};

    #[test]
    fn size_hints_snap_increments_and_preserve_aspect() {
        let hints = WindowSizeHints {
            minimum: Some((100, 100)),
            maximum: Some((800, 800)),
            base: Some((100, 100)),
            increment: Some((10, 10)),
            aspect: Some(((4, 3), (16, 9))),
        };
        assert_eq!(hints.constrain((257, 100)), (250, 140));
        assert_eq!(hints.constrain((110, 400)), (533, 400));
    }

    #[test]
    fn x11_metadata_is_bounded_on_utf8_boundaries() {
        let value = "x".repeat(X11_METADATA_BYTE_LIMIT - 1) + "é";
        let bounded = bounded_string(value).unwrap_or_default();
        assert_eq!(bounded.len(), X11_METADATA_BYTE_LIMIT - 1);
        assert!(bounded.is_char_boundary(bounded.len()));
    }
}
