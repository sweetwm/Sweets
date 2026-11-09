pub(crate) mod lua;

/// Static artwork centered over the desktop paint, below wallpaper clients.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackgroundArtwork {
    source: String,
    width: u16,
    opacity: u8,
}

impl Default for BackgroundArtwork {
    fn default() -> Self {
        Self {
            source: "builtin:sweets".to_owned(),
            width: 220,
            opacity: 25,
        }
    }
}

impl BackgroundArtwork {
    /// built-in identity or SVG file path
    pub fn source(&self) -> &str {
        &self.source
    }

    /// preferred width in logical pixels, preserving the SVG aspect ratio
    pub fn width(&self) -> u16 {
        self.width
    }

    /// additional opacity in integer percent
    pub fn opacity(&self) -> u8 {
        self.opacity
    }
}
