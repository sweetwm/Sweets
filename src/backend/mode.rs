use std::{env, error::Error, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackendMode {
    Nested,
    Native,
    /// offscreen multi-output backend used by automated presentation tests.
    Headless,
}

impl From<BackendMode> for sweets_config::ConfigBackend {
    fn from(mode: BackendMode) -> Self {
        match mode {
            BackendMode::Nested => Self::Nested,
            BackendMode::Native => Self::Native,
            BackendMode::Headless => Self::Headless,
        }
    }
}

impl BackendMode {
    pub(crate) fn from_env() -> Result<Self, BackendModeError> {
        let mode = match env::var("SWEETS_BACKEND") {
            Ok(value) => Self::parse(&value),
            Err(env::VarError::NotPresent) => Ok(Self::Nested),
            Err(error) => Err(BackendModeError::Unreadable(error)),
        }?;
        if mode == Self::Native
            && env::var("SWEETS_HEADLESS_OUTPUTS").is_ok_and(|value| has_synthetic_suffix(&value))
        {
            return Err(BackendModeError::SyntheticOutputRequiresHeadless);
        }
        Ok(mode)
    }

    fn parse(value: &str) -> Result<Self, BackendModeError> {
        match value {
            "" | "nested" => Ok(Self::Nested),
            "native" => Ok(Self::Native),
            "headless" => Ok(Self::Headless),
            value => Err(BackendModeError::Unknown(value.to_owned())),
        }
    }
}

/// whether any output entry carries a test-only suffix the native backend must refuse
fn has_synthetic_suffix(value: &str) -> bool {
    value.split(',').any(|entry| {
        // the name and geometry come first, so an output called "hdr" is not a suffix
        entry
            .trim()
            .split(':')
            .skip(2)
            .any(|suffix| suffix == "hdr" || suffix.starts_with("edid="))
    })
}

pub(crate) fn headless_output_specs()
-> Result<Vec<super::headless::HeadlessOutputSpec>, BackendModeError> {
    let value = match env::var("SWEETS_HEADLESS_OUTPUTS") {
        Ok(value) if !value.trim().is_empty() => value,
        Ok(_) | Err(env::VarError::NotPresent) => String::from("HEADLESS-1:1920x1080@1"),
        Err(error) => return Err(BackendModeError::Unreadable(error)),
    };
    value.split(',').map(parse_output_spec).collect()
}

fn parse_output_spec(entry: &str) -> Result<super::headless::HeadlessOutputSpec, BackendModeError> {
    let invalid = || BackendModeError::InvalidOutputs(entry.to_owned());
    let (name, geometry) = entry.trim().split_once(':').ok_or_else(invalid)?;
    let mut components = geometry.split(':');
    let geometry = components.next().ok_or_else(invalid)?;
    let mut internal = false;
    let mut hdr = false;
    let mut identity = super::output_config::OutputIdentity::default();
    let mut has_edid = false;
    for component in components {
        if component == "internal" && !internal {
            internal = true;
        } else if component == "hdr" && !hdr {
            hdr = true;
        } else if let Some(edid) = component.strip_prefix("edid=") {
            if has_edid {
                return Err(invalid());
            }
            let fields = edid.split(';').collect::<Vec<_>>();
            if fields.len() != 3
                || fields.iter().any(|field| {
                    field.is_empty()
                        || field.len() > 128
                        || !field.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
                })
            {
                return Err(invalid());
            }
            identity.make = Some(fields[0].to_owned());
            identity.model = Some(fields[1].to_owned());
            identity.serial = Some(fields[2].to_owned());
            has_edid = true;
        } else {
            return Err(invalid());
        }
    }
    let (size, scale) = geometry.split_once('@').ok_or_else(invalid)?;
    let (width, height) = size.split_once('x').ok_or_else(invalid)?;
    let width = width.trim().parse::<i32>().map_err(|_| invalid())?;
    let height = height.trim().parse::<i32>().map_err(|_| invalid())?;
    let scale = scale.trim().parse::<f64>().map_err(|_| invalid())?;
    if name.trim().is_empty() || width <= 0 || height <= 0 {
        return Err(invalid());
    }
    let units = (scale * 120.0).round();
    if !units.is_finite() || units <= 0.0 || units > f64::from(u16::MAX) {
        return Err(invalid());
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bounds are checked immediately above"
    )]
    let scale = sweets_config::MonitorScale::from_units(units as u16).ok_or_else(invalid)?;
    Ok(super::headless::HeadlessOutputSpec {
        name: name.trim().to_owned(),
        size: (width, height).into(),
        scale,
        internal,
        hdr,
        identity,
    })
}

#[derive(Debug)]
pub(crate) enum BackendModeError {
    Unknown(String),
    Unreadable(env::VarError),
    InvalidOutputs(String),
    SyntheticOutputRequiresHeadless,
}

impl fmt::Display for BackendModeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(value) => write!(
                formatter,
                "unknown SWEETS_BACKEND value '{value}'; expected 'nested', 'native', or 'headless'"
            ),
            Self::Unreadable(error) => write!(formatter, "could not read SWEETS_BACKEND: {error}"),
            Self::InvalidOutputs(entry) => write!(
                formatter,
                "invalid SWEETS_HEADLESS_OUTPUTS entry '{entry}'; \
                 expected NAME:WIDTHxHEIGHT@SCALE[:internal][:hdr][:edid=MAKE;MODEL;SERIAL]"
            ),
            Self::SyntheticOutputRequiresHeadless => {
                write!(
                    formatter,
                    "synthetic EDID and HDR outputs require SWEETS_BACKEND=headless"
                )
            }
        }
    }
}

impl Error for BackendModeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unknown(_) | Self::InvalidOutputs(_) | Self::SyntheticOutputRequiresHeadless => {
                None
            }
            Self::Unreadable(error) => Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{has_synthetic_suffix, parse_output_spec};

    #[test]
    fn synthetic_suffixes_survive_the_grammar_and_native_mode_can_see_them() {
        let outputs = "DP-1:800x600@1:edid=DEL;Panel;A,DP-2:800x600@1:edid=DEL;Panel;B"
            .split(',')
            .map(parse_output_spec)
            .collect::<Result<Vec<_>, _>>()
            .expect("two outputs parse independently");
        assert_eq!(outputs[1].identity.serial.as_deref(), Some("B"));
        assert!(parse_output_spec("DP-1:800x600@1:edid=DEL,Panel,B").is_err());
        let combined = parse_output_spec("HL-1:800x600@1.5:internal:hdr:edid=DEL;Panel;A")
            .expect("combined suffixes");
        assert!(combined.hdr && combined.internal);
        assert!(!parse_output_spec("HL-1:800x600@1").expect("SDR output").hdr);
        assert!(parse_output_spec("HL-1:800x600@1:hdr:hdr").is_err());

        assert!(has_synthetic_suffix("HL-1:800x600@1, HL-2:800x600@1:hdr "));
        assert!(has_synthetic_suffix("HL-1:800x600@1:edid=DEL;Panel;A"));
        assert!(!has_synthetic_suffix(
            "hdr:800x600@1,HL-2:800x600@1:internal"
        ));
    }
}
