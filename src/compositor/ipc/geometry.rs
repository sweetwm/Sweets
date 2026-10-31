use sweets_config::{FloatingGeometryPreset, WindowAnchor};
use sweets_ipc::{ErrorCode, IpcError, RuleAnchor, WindowFloatingGeometry};

pub(super) fn preset(request: &WindowFloatingGeometry) -> Result<FloatingGeometryPreset, IpcError> {
    let position = request.position.map(|position| {
        let anchor = match position.anchor {
            RuleAnchor::Center => WindowAnchor::Center,
            RuleAnchor::TopLeft => WindowAnchor::TopLeft,
            RuleAnchor::Top => WindowAnchor::Top,
            RuleAnchor::TopRight => WindowAnchor::TopRight,
            RuleAnchor::Left => WindowAnchor::Left,
            RuleAnchor::Right => WindowAnchor::Right,
            RuleAnchor::BottomLeft => WindowAnchor::BottomLeft,
            RuleAnchor::Bottom => WindowAnchor::Bottom,
            RuleAnchor::BottomRight => WindowAnchor::BottomRight,
        };
        (anchor, position.x, position.y)
    });
    FloatingGeometryPreset::anchored(request.width, request.height, position).ok_or_else(|| {
        tracing::debug!("floating geometry IPC refused an invalid or empty preset");
        IpcError::new(ErrorCode::InvalidRequest,
            "provide width, height or position; sizes must be finite in (0, 16384], offsets in [0, 16384]")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sweets_ipc::{FloatingPosition, WindowId};

    #[test]
    fn geometry_boundary_rejects_invalid_numbers_and_empty_presets() {
        let mut request = WindowFloatingGeometry {
            window: WindowId(42),
            width: None,
            height: None,
            position: None,
        };
        assert!(preset(&request).is_err());
        for invalid in [0.0, -1.0, 16385.0, f64::NAN, f64::INFINITY] {
            request.width = Some(invalid);
            assert!(preset(&request).is_err(), "accepted {invalid}");
        }
        request.width = Some(0.5);
        request.position = Some(FloatingPosition {
            anchor: RuleAnchor::BottomRight,
            x: 0.0,
            y: 0.25,
        });
        assert!(preset(&request).is_ok());
        request.position.as_mut().expect("position").x = -1.0;
        assert!(preset(&request).is_err());
    }
}
