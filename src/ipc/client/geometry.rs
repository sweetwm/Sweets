use std::collections::HashSet;

use sweets_ipc::{FloatingPosition, RuleAnchor, WindowFloatingGeometry, WindowId};

use super::Error;

pub(super) fn parse(window: WindowId, fields: &[&str]) -> Result<WindowFloatingGeometry, Error> {
    let mut request = WindowFloatingGeometry {
        window,
        width: None,
        height: None,
        position: None,
    };
    let mut seen = HashSet::new();
    let mut anchor = None;
    let (mut x, mut y) = (0.0, 0.0);
    for field in fields {
        let (key, value) = field
            .split_once('=')
            .ok_or_else(|| usage("geometry arguments must be key=value"))?;
        if !seen.insert(key) {
            return Err(usage("duplicate floating geometry field"));
        }
        match key {
            "width" => request.width = Some(number(value, false)?),
            "height" => request.height = Some(number(value, false)?),
            "x" => x = number(value, true)?,
            "y" => y = number(value, true)?,
            "anchor" => {
                anchor = Some(match value {
                    "center" => RuleAnchor::Center,
                    "top-left" => RuleAnchor::TopLeft,
                    "top" => RuleAnchor::Top,
                    "top-right" => RuleAnchor::TopRight,
                    "left" => RuleAnchor::Left,
                    "right" => RuleAnchor::Right,
                    "bottom-left" => RuleAnchor::BottomLeft,
                    "bottom" => RuleAnchor::Bottom,
                    "bottom-right" => RuleAnchor::BottomRight,
                    _ => return Err(usage("unknown floating geometry anchor")),
                })
            }
            _ => return Err(usage("unknown floating geometry field")),
        }
    }
    if (seen.contains("x") || seen.contains("y")) && anchor.is_none() {
        return Err(usage("floating geometry offsets require anchor=NAME"));
    }
    request.position = anchor.map(|anchor| FloatingPosition { anchor, x, y });
    if request.width.is_none() && request.height.is_none() && request.position.is_none() {
        return Err(usage("provide width, height or anchor"));
    }
    Ok(request)
}

fn number(value: &str, offset: bool) -> Result<f64, Error> {
    let value: f64 = value
        .parse()
        .map_err(|_| usage("invalid geometry number"))?;
    if !value.is_finite() || value < 0.0 || (!offset && value == 0.0) || value > 16384.0 {
        return Err(usage(
            "geometry sizes must be in (0, 16384], offsets in [0, 16384]",
        ));
    }
    Ok(value)
}

fn usage(message: &str) -> Error {
    Error::Usage(message.to_owned())
}
