use super::{LayoutEdges, LayoutGaps, LayoutKind};

/// one level of the appearance override chain, each field None to inherit
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct StyleLayer {
    border_width: Option<i32>,
    gaps_inner: Option<i32>,
    gaps_outer: Option<LayoutEdges>,
    gaps_smart: Option<bool>,
    corner_radius: Option<sweets_config::CornerRadius>,
}

impl StyleLayer {
    pub(crate) fn from_config(style: sweets_config::StyleOverride) -> Self {
        Self {
            border_width: style.border().width().map(i32::from),
            gaps_inner: style.gaps().inner().map(i32::from),
            gaps_outer: style.gaps().outer().map(LayoutEdges::from_config),
            gaps_smart: style.gaps().smart(),
            corner_radius: style.window().corner_radius(),
        }
    }

    /// gaps with every field this level sets replaced
    pub(crate) fn over_gaps(self, gaps: LayoutGaps) -> LayoutGaps {
        LayoutGaps::new(
            self.gaps_inner.unwrap_or(gaps.inner),
            self.gaps_outer.unwrap_or(gaps.outer),
            self.gaps_smart.unwrap_or(gaps.smart),
        )
    }

    pub(crate) fn border_width(self) -> Option<i32> {
        self.border_width
    }

    pub(crate) fn corner_radius(self) -> Option<sweets_config::CornerRadius> {
        self.corner_radius
    }

    #[cfg(test)]
    pub(crate) fn with_border_width(mut self, width: i32) -> Self {
        self.border_width = Some(width.max(0));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_gaps(
        mut self,
        inner: Option<i32>,
        outer: Option<LayoutEdges>,
        smart: Option<bool>,
    ) -> Self {
        self.gaps_inner = inner.map(|value| value.max(0));
        self.gaps_outer = outer;
        self.gaps_smart = smart;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_corner_radius(mut self, radius: sweets_config::CornerRadius) -> Self {
        self.corner_radius = Some(radius);
        self
    }
}

/// the layout level of the chain, one layer per layout
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LayoutStyleOverrides {
    styles: [StyleLayer; LayoutKind::ALL.len()],
}

impl LayoutStyleOverrides {
    pub(crate) fn from_config(config: sweets_config::LayoutStylesConfig) -> Self {
        let mut overrides = Self::default();
        for layout in LayoutKind::ALL {
            overrides.styles[layout.style_index()] = StyleLayer::from_config(config.get(layout));
        }
        overrides
    }

    pub(crate) fn get(self, layout: LayoutKind) -> StyleLayer {
        self.styles[layout.style_index()]
    }

    #[cfg(test)]
    pub(crate) fn with_border_widths(widths: &[(LayoutKind, i32)]) -> Self {
        let mut overrides = Self::default();
        for (layout, width) in widths {
            let style = &mut overrides.styles[layout.style_index()];
            *style = style.with_border_width(*width);
        }
        overrides
    }

    #[cfg(test)]
    pub(crate) fn with_gaps(
        mut self,
        layout: LayoutKind,
        inner: Option<i32>,
        outer: Option<LayoutEdges>,
        smart: Option<bool>,
    ) -> Self {
        let style = &mut self.styles[layout.style_index()];
        *style = style.with_gaps(inner, outer, smart);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_corner_radius(
        mut self,
        layout: LayoutKind,
        radius: sweets_config::CornerRadius,
    ) -> Self {
        let style = &mut self.styles[layout.style_index()];
        *style = style.with_corner_radius(radius);
        self
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::{LayoutEdges, LayoutKind, LayoutStyleOverrides, StyleLayer};

    #[test]
    fn distinct_lua_styles_stay_with_each_layout() {
        let styles = LayoutKind::ALL.into_iter().rev().zip(1_u16..);
        let mut source = String::new();
        for (layout, value) in styles.clone() {
            writeln!(
                source,
                "sweets.layout_style(\"{}\", {{ border = {{width = {value}}}, \
                 gaps = {{inner = {value}, outer = {value}, smart = false}}, \
                 window = {{corner_radius = {value}}} }})",
                layout.name(),
            )
            .expect("write layout style");
        }
        let config = sweets_config::load_source("layout-styles.lua", source.as_bytes())
            .expect("load layout styles");
        let overrides = LayoutStyleOverrides::from_config(config.layout_styles());
        for (layout, value) in styles {
            let pixels = i32::from(value);
            assert_eq!(
                overrides.get(layout),
                StyleLayer {
                    border_width: Some(pixels),
                    gaps_inner: Some(pixels),
                    gaps_outer: Some(LayoutEdges::uniform(pixels)),
                    gaps_smart: Some(false),
                    corner_radius: Some(sweets_config::CornerRadius::uniform(value)),
                },
                "style for {}",
                layout.name(),
            );
        }
    }
}
