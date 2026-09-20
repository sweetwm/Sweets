use std::{env, error::Error, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackendMode {
    Nested,
    Native,
    /// offscreen multi-output backend used by automated presentation tests.
    Headless,
}

impl BackendMode {
    pub(crate) fn from_env() -> Result<Self, BackendModeError> {
        match env::var("SWEETS_BACKEND") {
            Ok(value) => Self::parse(&value),
            Err(env::VarError::NotPresent) => Ok(Self::Nested),
            Err(error) => Err(BackendModeError::Unreadable(error)),
        }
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
    let (geometry, internal) = match geometry.split_once(':') {
        Some((geometry, "internal")) => (geometry, true),
        Some(_) => return Err(invalid()),
        None => (geometry, false),
    };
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
    })
}

#[derive(Debug)]
pub(crate) enum BackendModeError {
    Unknown(String),
    Unreadable(env::VarError),
    InvalidOutputs(String),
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
                 expected NAME:WIDTHxHEIGHT@SCALE[:internal]"
            ),
        }
    }
}

impl Error for BackendModeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unknown(_) | Self::InvalidOutputs(_) => None,
            Self::Unreadable(error) => Some(error),
        }
    }
}
