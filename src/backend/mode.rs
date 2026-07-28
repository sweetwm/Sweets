use std::{env, error::Error, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackendMode {
    Nested,
    Native,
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
            value => Err(BackendModeError::Unknown(value.to_owned())),
        }
    }
}

#[derive(Debug)]
pub(crate) enum BackendModeError {
    Unknown(String),
    Unreadable(env::VarError),
}

impl fmt::Display for BackendModeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(value) => write!(
                formatter,
                "unknown SWEETS_BACKEND value '{value}'; expected 'nested' or 'native'"
            ),
            Self::Unreadable(error) => write!(formatter, "could not read SWEETS_BACKEND: {error}"),
        }
    }
}

impl Error for BackendModeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unknown(_) => None,
            Self::Unreadable(error) => Some(error),
        }
    }
}
