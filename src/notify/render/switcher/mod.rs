use pangocairo::{
    cairo::{Context, Format, ImageSurface},
    pango::{EllipsizeMode, Layout, Weight},
};
use smithay::utils::{Logical, Point, Rectangle, Size};
use sweets_config::{RecentWindowsConfig, RecentWindowsStyle};

use super::{
    layout::{scaled_font, single_line_layout, weighted_resized_font},
    mode::logical_extent,
    validate_allocation, validate_output,
};
use crate::notify::{
    SwitcherContent,
    worker::{OutputSpec, RenderedOverlay},
};

pub(super) mod icon;
mod layout;
mod paint;
mod preview;
mod strip;
use layout::{maximum_panel_height, panel_width, visible_entries};

const PANEL_PADDING: i32 = 12;
const ROW_PADDING_X: i32 = 10;
const ROW_PADDING_Y: i32 = 7;
const ICON_GAP: i32 = 12;
const ROW_GAP: i32 = 2;
pub(super) const MAX_RASTER_SCALE: i32 = 4;
const SELECTED_SECONDARY_ALPHA: f64 = 0.78;

/// rasterizes the switcher panel for one output and centers it there
pub(crate) fn render_switcher(
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    output: OutputSpec,
) -> Result<(RenderedOverlay, Option<Rectangle<i32, Logical>>), String> {
    validate_output(&output)?;
    if content.rows.is_empty() {
        return Err(format!("output {} switcher has no rows", output.name));
    }
    if style.style() == RecentWindowsStyle::Icons {
        return strip::render(content, style, output);
    }
    let panel = measure(content, style, &output)?;
    rasterize(
        output,
        panel.scale,
        (panel.width, panel.height).into(),
        panel.preview,
        |context| paint::paint(context, content, style, &panel),
    )
}

fn rasterize(
    output: OutputSpec,
    scale: i32,
    size: Size<i32, Logical>,
    preview: Option<Rectangle<i32, Logical>>,
    paint: impl FnOnce(&Context) -> Result<(), String>,
) -> Result<(RenderedOverlay, Option<Rectangle<i32, Logical>>), String> {
    validate_allocation(size.w, size.h, &output.name)?;

    let surface = ImageSurface::create(Format::ARgb32, size.w, size.h)
        .map_err(|error| format!("creating switcher surface for {}: {error}", output.name))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating switcher context for {}: {error}", output.name))?;
    paint(&context)?;
    drop(context);
    surface.flush();
    let pixels = surface
        .take_data()
        .map_err(|error| format!("reading switcher pixels for {}: {error}", output.name))?
        .to_vec();

    let logical =
        Size::<i32, Logical>::from((logical_extent(size.w, scale), logical_extent(size.h, scale)));
    let location = center(output.location, output.size, logical);
    let preview = preview.map(|area| {
        Rectangle::new(
            location + area.loc.downscale(scale),
            area.size.downscale(scale),
        )
    });
    Ok((
        RenderedOverlay {
            output_name: output.name,
            location,
            pixel_size: Size::from((size.w, size.h)),
            buffer_scale: scale,
            pixels,
        },
        preview,
    ))
}

/// the panel's physical extent, its rows laid out, and the contiguous run of
/// them it has room for
struct MeasuredPanel {
    scale: i32,
    width: i32,
    list_width: i32,
    preview: Option<Rectangle<i32, Logical>>,
    height: i32,
    row_height: i32,
    icon_edge: i32,
    rows: Vec<MeasuredRow>,
    visible: std::ops::Range<usize>,
}

struct MeasuredRow {
    title: Layout,
    app_id: Option<Layout>,
}

impl MeasuredRow {
    fn text_height(&self) -> i32 {
        self.title.pixel_size().1.max(1)
            + self
                .app_id
                .as_ref()
                .map_or(0, |layout| layout.pixel_size().1.max(1))
    }
}

fn measure(
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    output: &OutputSpec,
) -> Result<MeasuredPanel, String> {
    let scale = output.scale.ceil().clamp(1.0, f64::from(MAX_RASTER_SCALE)) as i32;
    let (width, list_width, preview_size) = preview::measure(
        content.preview.is_some(),
        output.size,
        panel_width(output.size.w, scale),
        scale,
    );
    // the column is reserved for the whole panel so the titles line up, but
    // only when some window actually has an icon: a session of terminals would
    // otherwise pay for an empty column on every row
    let icon_edge = if content.rows.iter().any(|row| row.icon.is_some()) {
        style.icon_size().saturating_mul(scale)
    } else {
        0
    };
    let icon_column = if icon_edge > 0 {
        icon_edge + ICON_GAP * scale
    } else {
        0
    };
    let text_width =
        (list_width - (PANEL_PADDING + ROW_PADDING_X) * 2 * scale - icon_column).max(scale);

    let surface = ImageSurface::create(Format::ARgb32, 1, 1)
        .map_err(|error| format!("creating switcher measurement surface: {error}"))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating switcher measurement context: {error}"))?;
    let base = scaled_font(style.font(), scale);
    let title_font = weighted_resized_font(&base, Weight::Bold, 1.0);
    let app_font = weighted_resized_font(&base, Weight::Normal, 0.82);
    let line =
        |text: &str, font| single_line_layout(&context, text, font, text_width, EllipsizeMode::End);
    let rows = content
        .rows
        .iter()
        .map(|row| MeasuredRow {
            title: line(&row.title, &title_font),
            app_id: (!row.app_id.is_empty()).then(|| line(&row.app_id, &app_font)),
        })
        .collect::<Vec<_>>();
    let row_height = rows
        .iter()
        .map(MeasuredRow::text_height)
        .max()
        .unwrap_or(scale)
        .max(icon_edge)
        .saturating_add(ROW_PADDING_Y * 2 * scale);

    let visible = visible_entries(
        rows.len(),
        content.selected,
        row_height + ROW_GAP * scale,
        maximum_panel_height(output.size.h, scale) - PANEL_PADDING * 2 * scale,
    );
    let height = PANEL_PADDING * 2 * scale
        + (row_height * visible.len() as i32)
        + (ROW_GAP * scale * visible.len().saturating_sub(1) as i32);
    let height = height.max(preview_size.map_or(0, |size| size.h + PANEL_PADDING * 2 * scale));
    let preview = preview_size.and_then(|size| {
        preview::fit_inside_panel(
            Rectangle::new((list_width, (height - size.h) / 2).into(), size),
            (width, height).into(),
            style.corner_radius() * scale,
            scale,
        )
    });
    Ok(MeasuredPanel {
        scale,
        width,
        list_width,
        preview,
        height,
        row_height,
        icon_edge,
        rows,
        visible,
    })
}

fn center(
    origin: Point<i32, Logical>,
    output: Size<i32, Logical>,
    panel: Size<i32, Logical>,
) -> Point<i32, Logical> {
    origin
        + Point::from((
            ((output.w - panel.w) / 2).max(0),
            ((output.h - panel.h) / 2).max(0),
        ))
}
