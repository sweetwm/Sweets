use smithay::backend::renderer::element::{Element, NamespacedElement};

use crate::capture::ScenePurpose;

/// rreview identities stay separate from their sources and each capture purpose
pub(super) fn preview<E: Element>(element: E, purpose: ScenePurpose) -> NamespacedElement<E> {
    NamespacedElement::new(element, namespace(purpose))
}

pub(super) fn namespace(purpose: ScenePurpose) -> usize {
    match purpose {
        ScenePurpose::Display => 1,
        ScenePurpose::Capture(sweets_config::CaptureKind::OneShot) => 2,
        ScenePurpose::Capture(sweets_config::CaptureKind::Stream) => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::element::{
        Kind,
        solid::{SolidColorBuffer, SolidColorRenderElement},
    };

    #[test]
    fn preview_damage_stays_stable_and_does_not_claim_other_representations() {
        let buffer = SolidColorBuffer::new((40, 30), [1.0, 0.0, 0.0, 1.0]);
        let source =
            || SolidColorRenderElement::from_buffer(&buffer, (0, 0), 1.0, 1.0, Kind::Unspecified);
        let display = preview(source(), ScenePurpose::Display);
        assert_ne!(display.id(), source().id());
        assert_eq!(display.current_commit(), source().current_commit());
        assert!(
            display
                .damage_since(1.0.into(), Some(display.current_commit()))
                .is_empty()
        );
        assert!(!display.damage_since(1.0.into(), None).is_empty());
        assert_eq!(display.id(), preview(source(), ScenePurpose::Display).id());
        let shot = preview(
            source(),
            ScenePurpose::Capture(sweets_config::CaptureKind::OneShot),
        );
        let stream = preview(
            source(),
            ScenePurpose::Capture(sweets_config::CaptureKind::Stream),
        );
        assert_ne!(display.id(), shot.id());
        assert_ne!(display.id(), stream.id());
        assert_ne!(shot.id(), stream.id());
    }
}
