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
        if let Some(basis) = share_basis(value, Self::PROPORTION_MIN, Self::PROPORTION_DENOMINATOR)
        {
            return Some(Self::Proportion(basis));
        }
        (value > 1.0 && value.fract() == 0.0 && value <= f64::from(Self::FIXED_MAX))
            .then_some(Self::Fixed(value as u16))
    }
}

/// rounds a share to basis points once it is known to lie in `min..=max`
fn share_basis(share: f64, min: u16, max: u16) -> Option<u16> {
    // far below one basis point: a computed `0.11 - 0.1` is just under `0.01`
    const FLOAT_ERROR: f64 = 1e-9;
    let bound = |basis: u16| f64::from(basis) / f64::from(ColumnWidth::PROPORTION_DENOMINATOR);
    (bound(min) - FLOAT_ERROR..=bound(max) + FLOAT_ERROR)
        .contains(&share)
        .then(|| (share * f64::from(ColumnWidth::PROPORTION_DENOMINATOR)).round() as u16)
}

impl Default for ColumnWidth {
    fn default() -> Self {
        Self::Proportion(Self::PROPORTION_DENOMINATOR / 2)
    }
}

/// widths cycle_column_width walks, in the order they were written
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnWidthPresets {
    entries: [ColumnWidth; Self::MAX],
    len: u8,
}

impl ColumnWidthPresets {
    pub const MAX: usize = 8;

    /// presets from a list of one to eight distinct widths
    pub fn new(widths: &[ColumnWidth]) -> Option<Self> {
        if widths.is_empty() || widths.len() > Self::MAX {
            return None;
        }
        let mut entries = [ColumnWidth::default(); Self::MAX];
        for (index, width) in widths.iter().enumerate() {
            if widths[..index].contains(width) {
                return None;
            }
            entries[index] = *width;
        }
        Some(Self {
            entries,
            len: u8::try_from(widths.len()).ok()?,
        })
    }

    pub fn as_slice(&self) -> &[ColumnWidth] {
        &self.entries[..usize::from(self.len)]
    }
}

impl Default for ColumnWidthPresets {
    fn default() -> Self {
        let mut entries = [ColumnWidth::default(); Self::MAX];
        entries[..4].copy_from_slice(&[
            ColumnWidth::Proportion(3_333),
            ColumnWidth::Proportion(5_000),
            ColumnWidth::Proportion(6_667),
            ColumnWidth::Proportion(ColumnWidth::PROPORTION_DENOMINATOR),
        ]);
        Self { entries, len: 4 }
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

/// how focusing a column moves the view
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ScrollingFocus {
    /// scroll only as far as the column needs
    #[default]
    Fit,
    /// put the column in the middle of the lane
    Center,
    /// fit while the column and the anchor share the lane, center once they cannot
    CenterOnOverflow,
}

impl ScrollingFocus {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "fit" => Some(Self::Fit),
            "center" => Some(Self::Center),
            "center_on_overflow" => Some(Self::CenterOnOverflow),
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

/// which way a strip grows from its first column
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StripDirection {
    #[default]
    Right,
    Left,
    Down,
    Up,
}

impl StripDirection {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            "down" => Some(Self::Down),
            "up" => Some(Self::Up),
            _ => None,
        }
    }

    /// whether columns are laid out along the x axis
    pub const fn horizontal(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    /// the strip grows toward smaller screen coordinates
    pub const fn reversed(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }

    /// the next direction clockwise, matching a master position rotating
    /// left, top, right, bottom
    pub const fn clockwise(self) -> Self {
        match self {
            Self::Right => Self::Down,
            Self::Down => Self::Left,
            Self::Left => Self::Up,
            Self::Up => Self::Right,
        }
    }

    pub const fn counterclockwise(self) -> Self {
        match self {
            Self::Right => Self::Up,
            Self::Up => Self::Left,
            Self::Left => Self::Down,
            Self::Down => Self::Right,
        }
    }
}

/// The configured strip direction before a workspace has a work area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StripDirectionPreference {
    Fixed(StripDirection),
    Auto,
}

impl StripDirectionPreference {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name == "auto" {
            Some(Self::Auto)
        } else {
            StripDirection::parse(name).map(Self::Fixed)
        }
    }

    /// Automatic strips grow down in portrait and right otherwise.
    pub fn resolve(self, portrait: bool) -> StripDirection {
        match self {
            Self::Fixed(direction) => direction,
            Self::Auto if portrait => StripDirection::Down,
            Self::Auto => StripDirection::Right,
        }
    }
}

/// scrolling settings that a monitor or workspace can supply
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScrollingOverride {
    column_width: Option<ColumnWidth>,
    column_widths: Option<ColumnWidthPresets>,
    single_column: Option<SingleColumn>,
    narrow_strip: Option<NarrowStrip>,
    focus: Option<ScrollingFocus>,
}

impl ScrollingOverride {
    /// replace only the fields declared at this level
    pub fn apply(self, base: ScrollingConfig) -> ScrollingConfig {
        ScrollingConfig {
            column_width: self.column_width.unwrap_or(base.column_width),
            column_widths: self.column_widths.unwrap_or(base.column_widths),
            single_column: self.single_column.unwrap_or(base.single_column),
            narrow_strip: self.narrow_strip.unwrap_or(base.narrow_strip),
            focus: self.focus.unwrap_or(base.focus),
            ..base
        }
    }
}

/// policy of scrolling layout
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScrollingConfig {
    column_width: ColumnWidth,
    column_widths: ColumnWidthPresets,
    member_sizes: ColumnWidthPresets,
    single_column: SingleColumn,
    narrow_strip: NarrowStrip,
    resize_step: u16,
    focus: ScrollingFocus,
    follow_min_visible: u16,
    wrap_focus: bool,
    drag_edge_scroll: bool,
    direction: StripDirectionPreference,
}

impl Default for ScrollingConfig {
    fn default() -> Self {
        Self::new(
            ColumnWidth::default(),
            SingleColumn::default(),
            NarrowStrip::default(),
        )
    }
}

impl ScrollingConfig {
    /// one keyboard step, in basis points of the lane
    pub const DEFAULT_RESIZE_STEP: u16 = 1_000;
    pub const RESIZE_STEP_MIN: u16 = 100;
    pub const RESIZE_STEP_MAX: u16 = 5_000;

    /// policy with the placement fields given and every other field at its default
    pub fn new(
        column_width: ColumnWidth,
        single_column: SingleColumn,
        narrow_strip: NarrowStrip,
    ) -> Self {
        Self {
            column_width,
            column_widths: ColumnWidthPresets::default(),
            member_sizes: ColumnWidthPresets::default(),
            single_column,
            narrow_strip,
            resize_step: Self::DEFAULT_RESIZE_STEP,
            focus: ScrollingFocus::default(),
            follow_min_visible: 0,
            wrap_focus: false,
            drag_edge_scroll: false,
            direction: StripDirectionPreference::Fixed(StripDirection::default()),
        }
    }

    /// widths `cycle_column_width` walks
    pub fn column_widths(&self) -> &[ColumnWidth] {
        self.column_widths.as_slice()
    }

    /// cross-axis slot sizes walked by `cycle_member_size`
    pub fn member_sizes(&self) -> &[ColumnWidth] {
        self.member_sizes.as_slice()
    }

    /// one keyboard width step, in basis points of the lane
    pub fn resize_step(self) -> u16 {
        self.resize_step
    }

    pub fn focus(self) -> ScrollingFocus {
        self.focus
    }

    pub fn follow_min_visible(self) -> u16 {
        self.follow_min_visible
    }

    pub fn wrap_focus(self) -> bool {
        self.wrap_focus
    }

    /// Pan the strip while a window move or pointer data drag dwells at an outer edge.
    pub fn drag_edge_scroll(self) -> bool {
        self.drag_edge_scroll
    }

    pub(crate) fn set_drag_edge_scroll(&mut self, enabled: bool) {
        self.drag_edge_scroll = enabled;
    }

    pub fn direction(self) -> StripDirectionPreference {
        self.direction
    }

    pub(crate) fn set_direction(&mut self, direction: StripDirectionPreference) {
        self.direction = direction;
    }

    /// settings that can move or resize columns during a retile
    pub fn column_placement(self) -> (ColumnWidth, SingleColumn, NarrowStrip) {
        (self.column_width, self.single_column, self.narrow_strip)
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

    pub(crate) fn set_member_sizes(&mut self, presets: ColumnWidthPresets) {
        self.member_sizes = presets;
    }

    pub(crate) fn set_resize_step(&mut self, step: u16) {
        self.resize_step = step;
    }

    pub(crate) fn set_follow_min_visible(&mut self, share: u16) {
        self.follow_min_visible = share;
    }

    pub(crate) fn set_wrap_focus(&mut self, wrap: bool) {
        self.wrap_focus = wrap;
    }
}

#[cfg(test)]
mod tests {
    use super::{ColumnWidth, NarrowStrip, ScrollingFocus, SingleColumn, StripDirection};
    use crate::{LayoutKind, load_source};

    #[test]
    fn scoped_scrolling_accepts_only_the_shared_placement_fields() {
        for (declaration, path) in [
            (r#"sweets.monitor("DP-1", "#, "monitor.scrolling"),
            ("sweets.workspace(2, ", "workspace.scrolling"),
        ] {
            let valid = format!("{declaration}{{ scrolling = {{ column_width = 240 }} }})");
            assert!(load_source("scrolling.lua", valid.as_bytes()).is_ok());
            for table in [
                "false",
                "{}",
                "{ column_width = 0.02 }",
                "{ column_widths = { 0.5, 0.50004 } }",
                r#"{ focus = "middle" }"#,
                r#"{ single_column = "right" }"#,
                r#"{ narrow_strip = "left" }"#,
                r#"{ direction = "down" }"#,
                "{ member_sizes = { 0.5 } }",
                "{ resize_step = 0.2 }",
                "{ drag_edge_scroll = true }",
                "{ follow_min_visible = 0.2 }",
                "{ wrap_focus = true }",
            ] {
                let source = format!("{declaration}{{ scrolling = {table} }})");
                let error = load_source("scrolling.lua", source.as_bytes())
                    .expect_err("invalid scoped scrolling must reject the config");
                assert!(error.to_string().contains(path), "{source}: {error}");
            }
        }
    }

    #[test]
    fn the_scrolling_policy_is_validated_at_the_boundary() {
        let config = load_source(
            "scrolling.lua",
            br#"
                sweets.layout({ default = "scrolling" })
                sweets.scrolling({
                    column_width = 800,
                    column_widths = { 0.25, 1200, 1.0 },
                    member_sizes = { 0.25, 360, 0.75 },
                    resize_step = 0.05,
                    focus = "center_on_overflow",
                    follow_min_visible = 0.4,
                    wrap_focus = true,
                    drag_edge_scroll = true,
                    single_column = "center",
                    narrow_strip = "start",
                    direction = "up",
                })
                sweets.window_rule({ app_id = "firefox", column_width = 0.75 })
            "#,
        )
        .unwrap_or_else(|error| panic!("scrolling config should load: {error}"));
        assert_eq!(config.layout().default_layout(), LayoutKind::Scrolling);
        let scrolling = config.scrolling();
        assert_eq!(scrolling.column_width(), ColumnWidth::Fixed(800));
        assert_eq!(scrolling.single_column(), SingleColumn::Center);
        assert_eq!(scrolling.narrow_strip(), NarrowStrip::Start);
        assert_eq!(
            scrolling.column_widths(),
            [
                ColumnWidth::Proportion(2_500),
                ColumnWidth::Fixed(1_200),
                ColumnWidth::Proportion(10_000),
            ]
        );
        assert_eq!(
            scrolling.member_sizes(),
            [
                ColumnWidth::Proportion(2_500),
                ColumnWidth::Fixed(360),
                ColumnWidth::Proportion(7_500),
            ]
        );
        assert_eq!(scrolling.resize_step(), 500);
        assert_eq!(scrolling.focus(), ScrollingFocus::CenterOnOverflow);
        assert_eq!(scrolling.follow_min_visible(), 4_000);
        assert!(scrolling.wrap_focus());
        assert!(scrolling.drag_edge_scroll());
        assert_eq!(scrolling.direction().resolve(false), StripDirection::Up);
        let defaults = super::ScrollingConfig::default();
        assert_eq!(defaults.focus(), ScrollingFocus::Fit);
        assert_eq!(defaults.follow_min_visible(), 0);
        assert!(!defaults.wrap_focus());
        assert_eq!(defaults.direction().resolve(false), StripDirection::Right);
        let identity = crate::ViewIdentity::xdg(Some("firefox".to_owned()), None, false, false);
        let policy = config
            .resolve_opening_policy(&identity)
            .unwrap_or_else(|error| panic!("the rule resolves: {error}"));
        assert_eq!(policy.column_width(), Some(ColumnWidth::Proportion(7_500)));

        for rejected in [
            "sweets.scrolling({}) sweets.scrolling({})",
            "sweets.scrolling({ column_width = 0.01 })",
            "sweets.scrolling({ single_column = \"left\" })",
            "sweets.scrolling({ direction = \"sideways\" })",
            // equal once resolved to basis points
            "sweets.scrolling({ column_widths = { 0.5, 0.50004 } })",
            "sweets.scrolling({ column_widths = {} })",
            "sweets.scrolling({ column_widths = { 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9 } })",
            "sweets.scrolling({ column_widths = { [1] = 0.5, [3] = 0.7 } })",
            "sweets.scrolling({ member_sizes = {} })",
            "sweets.scrolling({ member_sizes = { 0.5, 0.50004 } })",
            "sweets.scrolling({ member_sizes = { [1] = 0.5, [3] = 0.7 } })",
            "sweets.scrolling({ member_sizes = { 0.01 } })",
            "sweets.scrolling({ member_sizes = { 16385 } })",
            "sweets.scrolling({ member_sizes = { 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9 } })",
            "sweets.scrolling({ resize_step = 0.6 })",
            "sweets.scrolling({ focus = \"fit_on_overflow\" })",
            "sweets.scrolling({ focus = true })",
            "sweets.scrolling({ follow_min_visible = 1.5 })",
            "sweets.scrolling({ follow_min_visible = -0.1 })",
            "sweets.scrolling({ wrap_focus = \"yes\" })",
            "sweets.scrolling({ resize_step = 0 })",
            r#"sweets.scrolling({ drag_edge_scroll = 1 })"#,
            r#"sweets.scrolling({ drag_edge_scroll = "yes" })"#,
            "sweets.window_rule({ app_id = \"a\", column_width = 1.5 })",
            "sweets.appearance_rule({ app_id = \"a\", column_width = 0.5 })",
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

    #[test]
    fn shares_beside_a_bound_are_refused_unless_it_is_float_error() {
        let load = |field: &str, value: &str| {
            let source = format!("sweets.scrolling({{ {field} = {value} }})");
            crate::load_source("share.lua", source.as_bytes()).map(|config| {
                let scrolling = config.scrolling();
                match field {
                    "resize_step" => scrolling.resize_step(),
                    "follow_min_visible" => scrolling.follow_min_visible(),
                    _ => match scrolling.column_width() {
                        ColumnWidth::Proportion(basis) | ColumnWidth::Fixed(basis) => basis,
                    },
                }
            })
        };
        for (field, value, stored) in [
            ("resize_step", "0.01", 100),
            ("resize_step", "0.11 - 0.1", 100),
            ("resize_step", "0.5", 5_000),
            ("follow_min_visible", "0", 0),
            ("follow_min_visible", "0.3 - 0.1 - 0.2", 0),
            ("follow_min_visible", "0.00004", 0),
            ("follow_min_visible", "1", 10_000),
            ("column_width", "0.15 - 0.1", 500),
            ("column_width", "1", 10_000),
            ("column_width", "1.1 - 0.1", 10_000),
            ("column_width", "2", 2),
        ] {
            assert_eq!(
                load(field, value).expect(value),
                stored,
                "{field} = {value}"
            );
        }
        for (field, value) in [
            ("resize_step", "0.00999"),
            ("resize_step", "0.50001"),
            ("resize_step", "0/0"),
            ("follow_min_visible", "-0.00001"),
            ("follow_min_visible", "1.00001"),
            ("follow_min_visible", "1/0"),
            ("column_width", "0.04999"),
            ("column_width", "1.00001"),
            ("column_width", "0"),
            ("column_width", "-1"),
        ] {
            assert!(load(field, value).is_err(), "{field} = {value}");
        }
    }
}
