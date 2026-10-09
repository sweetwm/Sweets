use std::{error::Error as StdError, fmt};

#[derive(Debug)]
pub(crate) struct Error {
    operation: &'static str,
    source: Option<Box<dyn StdError + Send + Sync>>,
}

impl Error {
    pub(super) fn new(operation: &'static str) -> Self {
        Self {
            operation,
            source: None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HDR {}", self.operation)?;
        if let Some(source) = &self.source {
            write!(f, ": {source}")?;
        }
        Ok(())
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source.as_deref().map(|source| source as &dyn StdError)
    }
}

pub(super) trait Context<T> {
    fn hdr_context(self, operation: &'static str) -> Result<T, Error>;
}

impl<T, E: StdError + Send + Sync + 'static> Context<T> for Result<T, E> {
    fn hdr_context(self, operation: &'static str) -> Result<T, Error> {
        self.map_err(|source| Error {
            operation,
            source: Some(Box::new(source)),
        })
    }
}
