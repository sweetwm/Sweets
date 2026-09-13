pub(crate) mod lua;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColumnWidth {
    Proportion(u16),
    Fixed(u16),
}

impl ColumnWidth {
    pub const PROPORTION_DENOMINATOR: u16 = 10_000;
    pub const PROPORTION_MIN: u16 = 500;
    pub const FIXED_MAX: u16 = 16_384;

    pub(crate) fn from_number(value: f64) -> Option<Self> {
        if !value.is_finite() || value <= 0.0 {
            return None;
        }
        if value <= 1.0 {
            let basis = (value * f64::from(Self::PROPORTION_DENOMINATOR)).round();
            return (basis >= f64::from(Self::PROPORTION_MIN))
                .then_some(Self::Proportion(basis as u16));
        }
        (value.fract() == 0.0 && value <= f64::from(Self::FIXED_MAX))
            .then_some(Self::Fixed(value as u16))
    }
}

impl Default for ColumnWidth {
    fn default() -> Self {
        Self::Proportion(Self::PROPORTION_DENOMINATOR / 2)
    }
}

/// placement of scrolling workspace's only column
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SingleColumn {
    #[default]
    Fill,
    Center,
    Start,
}

impl SingleColumn {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "fill" => Some(Self::Fill),
            "center" => Some(Self::Center),
            "start" => Some(Self::Start),
            _ => None,
        }
    }
}

/// placement of strip narrower than its lane
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NarrowStrip {
    /// strip is centered in the lane
    #[default]
    Center,
    /// strip starts at the lanes leading edge
    Start,
}

impl NarrowStrip {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "center" => Some(Self::Center),
            "start" => Some(Self::Start),
            _ => None,
        }
    }
}

/// policy of scrolling layout
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScrollingConfig {
    column_width: ColumnWidth,
    single_column: SingleColumn,
    narrow_strip: NarrowStrip,
}

impl ScrollingConfig {
    /// policy with every field given explicitly
    pub fn new(
        column_width: ColumnWidth,
        single_column: SingleColumn,
        narrow_strip: NarrowStrip,
    ) -> Self {
        Self {
            column_width,
            single_column,
            narrow_strip,
        }
    }

    /// width column is given when nothing else names one
    pub fn column_width(self) -> ColumnWidth {
        self.column_width
    }

    /// placement of workspaces only column
    pub fn single_column(self) -> SingleColumn {
        self.single_column
    }

    /// placement of strip narrower than its lane
    pub fn narrow_strip(self) -> NarrowStrip {
        self.narrow_strip
    }

    pub(crate) fn set_column_width(&mut self, width: ColumnWidth) {
        self.column_width = width;
    }

    pub(crate) fn set_single_column(&mut self, placement: SingleColumn) {
        self.single_column = placement;
    }

    pub(crate) fn set_narrow_strip(&mut self, placement: NarrowStrip) {
        self.narrow_strip = placement;
    }
}

#[cfg(test)]
mod tests {
    use super::{ColumnWidth, NarrowStrip, SingleColumn};
    use crate::{LayoutKind, load_source};

    #[test]
    fn the_scrolling_policy_is_validated_at_the_boundary() {
        let config = load_source(
            "scrolling.lua",
            br#"
                sweets.layout({ default = "scrolling" })
                sweets.scrolling({ column_width = 800, single_column = "center", narrow_strip = "start" })
            "#,
        )
        .unwrap_or_else(|error| panic!("scrolling config should load: {error}"));
        assert_eq!(config.layout().default_layout(), LayoutKind::Scrolling);
        let scrolling = config.scrolling();
        assert_eq!(scrolling.column_width(), ColumnWidth::Fixed(800));
        assert_eq!(scrolling.single_column(), SingleColumn::Center);
        assert_eq!(scrolling.narrow_strip(), NarrowStrip::Start);

        for rejected in [
            "sweets.scrolling({}) sweets.scrolling({})",
            "sweets.scrolling({ column_width = 0.01 })",
            "sweets.scrolling({ single_column = \"left\" })",
            "sweets.scrolling({ direction = \"right\" })",
        ] {
            assert!(
                load_source("scrolling.lua", rejected.as_bytes()).is_err(),
                "{rejected}"
            );
        }
    }

    #[test]
    fn a_column_width_follows_the_rule_length_convention() {
        assert_eq!(
            ColumnWidth::from_number(0.5),
            Some(ColumnWidth::Proportion(5_000))
        );
        assert_eq!(
            ColumnWidth::from_number(1.0),
            Some(ColumnWidth::Proportion(10_000))
        );
        assert_eq!(
            ColumnWidth::from_number(0.333),
            Some(ColumnWidth::Proportion(3_330))
        );
        assert_eq!(
            ColumnWidth::from_number(1200.0),
            Some(ColumnWidth::Fixed(1_200))
        );
        // below narrowest share, fractional pixel count and past the cap
        for rejected in [0.01, 0.0, -1.0, 1.5, 16_385.0, f64::NAN, f64::INFINITY] {
            assert_eq!(ColumnWidth::from_number(rejected), None, "{rejected}");
        }
    }
}
