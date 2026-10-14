use pangocairo::{
    cairo::{Context, Format, ImageSurface, Operator},
    pango::{EllipsizeMode, Layout, Weight},
};
use smithay::utils::{Logical, Point, Size};
use sweets_config::RecentWindowsConfig;

use super::{
    layout::{scaled_font, single_line_layout, weighted_resized_font},
    mode::logical_extent,
    set_source, show, validate_allocation, validate_output,
};
use crate::notify::{
    SwitcherContent, SwitcherRow,
    worker::{OutputSpec, RenderedOverlay},
};

pub(super) mod icon;

const PANEL_PADDING: i32 = 12;
const ROW_PADDING_X: i32 = 10;
const ROW_PADDING_Y: i32 = 7;
const ICON_GAP: i32 = 12;
const ROW_GAP: i32 = 2;
pub(super) const MAX_RASTER_SCALE: i32 = 4;
const MAX_WIDTH_SHARE: f64 = 0.6;
const MAX_HEIGHT_SHARE: f64 = 0.8;
const PREFERRED_WIDTH: i32 = 560;
const SELECTED_SECONDARY_ALPHA: f64 = 0.78;

/// rasterizes the switcher panel for one output and centers it there
pub(crate) fn render_switcher(
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    output: OutputSpec,
) -> Result<RenderedOverlay, String> {
    validate_output(&output)?;
    if content.rows.is_empty() {
        return Err(format!("output {} switcher has no rows", output.name));
    }
    let panel = measure(content, style, &output)?;
    validate_allocation(panel.width, panel.height, &output.name)?;

    let surface = ImageSurface::create(Format::ARgb32, panel.width, panel.height)
        .map_err(|error| format!("creating switcher surface for {}: {error}", output.name))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating switcher context for {}: {error}", output.name))?;
    paint(&context, content, style, &panel)?;
    drop(context);
    surface.flush();
    let pixels = surface
        .take_data()
        .map_err(|error| format!("reading switcher pixels for {}: {error}", output.name))?
        .to_vec();

    let logical = Size::<i32, Logical>::from((
        logical_extent(panel.width, panel.scale),
        logical_extent(panel.height, panel.scale),
    ));
    Ok(RenderedOverlay {
        output_name: output.name,
        location: center(output.location, output.size, logical),
        pixel_size: Size::from((panel.width, panel.height)),
        buffer_scale: panel.scale,
        pixels,
    })
}

/// the panel's physical extent, its rows laid out, and the contiguous run of
/// them it has room for
struct MeasuredPanel {
    scale: i32,
    width: i32,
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
    let width = panel_width(output.size.w, scale);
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
    let text_width = (width - (PANEL_PADDING + ROW_PADDING_X) * 2 * scale - icon_column).max(scale);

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

    let visible = visible_rows(
        rows.len(),
        content.selected,
        row_height + ROW_GAP * scale,
        maximum_panel_height(output.size.h, scale) - PANEL_PADDING * 2 * scale,
    );
    let height = PANEL_PADDING * 2 * scale
        + (row_height * visible.len() as i32)
        + (ROW_GAP * scale * visible.len().saturating_sub(1) as i32);
    Ok(MeasuredPanel {
        scale,
        width,
        height,
        row_height,
        icon_edge,
        rows,
        visible,
    })
}

fn paint(
    context: &Context,
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    panel: &MeasuredPanel,
) -> Result<(), String> {
    context.set_operator(Operator::Source);
    set_source(context, style.background().channels(), 1.0);
    context
        .paint()
        .map_err(|error| format!("painting the switcher background: {error}"))?;
    context.set_operator(Operator::Over);

    let mut y = PANEL_PADDING * panel.scale;
    for index in panel.visible.clone() {
        paint_row(
            context,
            style,
            &content.rows[index],
            &panel.rows[index],
            RowGeometry {
                y,
                width: panel.width - PANEL_PADDING * 2 * panel.scale,
                height: panel.row_height,
                icon_edge: panel.icon_edge,
                scale: panel.scale,
            },
            index == content.selected,
        )?;
        y += panel.row_height + ROW_GAP * panel.scale;
    }
    Ok(())
}

struct RowGeometry {
    y: i32,
    width: i32,
    height: i32,
    icon_edge: i32,
    scale: i32,
}

fn paint_row(
    context: &Context,
    style: &RecentWindowsConfig,
    row: &SwitcherRow,
    measured: &MeasuredRow,
    geometry: RowGeometry,
    selected: bool,
) -> Result<(), String> {
    let x = PANEL_PADDING * geometry.scale;
    if selected {
        set_source(context, style.selection().channels(), 1.0);
        context.rectangle(
            f64::from(x),
            f64::from(geometry.y),
            f64::from(geometry.width),
            f64::from(geometry.height),
        );
        context
            .fill()
            .map_err(|error| format!("painting the switcher selection: {error}"))?;
    }

    let mut text_x = x + ROW_PADDING_X * geometry.scale;
    if geometry.icon_edge > 0 {
        if let Some(image) = row.icon.as_ref() {
            icon::paint(
                context,
                image,
                text_x,
                geometry.y + (geometry.height - geometry.icon_edge) / 2,
                geometry.icon_edge,
            )?;
        }
        text_x += geometry.icon_edge + ICON_GAP * geometry.scale;
    }

    let title_height = measured.title.pixel_size().1.max(1);
    let app_height = measured
        .app_id
        .as_ref()
        .map_or(0, |layout| layout.pixel_size().1.max(1));
    let mut text_y = geometry.y + (geometry.height - title_height - app_height) / 2;
    show(
        context,
        &measured.title,
        text_x,
        text_y,
        style.text().channels(),
        1.0,
    );
    text_y += title_height;
    if let Some(app_id) = measured.app_id.as_ref() {
        let (colour, alpha) = if selected {
            (style.text().channels(), SELECTED_SECONDARY_ALPHA)
        } else {
            (style.secondary().channels(), 1.0)
        };
        show(context, app_id, text_x, text_y, colour, alpha);
    }
    Ok(())
}

/// the contiguous run of rows the panel shows, always containing the selection
fn visible_rows(
    rows: usize,
    selected: usize,
    row_pitch: i32,
    available: i32,
) -> std::ops::Range<usize> {
    let capacity = if row_pitch <= 0 {
        rows
    } else {
        (available / row_pitch).max(1) as usize
    }
    .min(rows)
    .max(1);
    let start = selected
        .saturating_sub(capacity / 2)
        .min(rows.saturating_sub(capacity));
    start..start + capacity
}

fn panel_width(output_width: i32, scale: i32) -> i32 {
    let maximum = ((f64::from(output_width) * MAX_WIDTH_SHARE) as i32).max(1);
    PREFERRED_WIDTH.min(maximum).max(1).saturating_mul(scale)
}

fn maximum_panel_height(output_height: i32, scale: i32) -> i32 {
    ((f64::from(output_height) * MAX_HEIGHT_SHARE) as i32)
        .max(1)
        .saturating_mul(scale)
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

#[cfg(test)]
mod tests {
    use super::visible_rows;

    #[test]
    fn the_visible_run_always_contains_the_selection() {
        // four rows fit, so a selection past them scrolls the run
        assert_eq!(visible_rows(10, 0, 10, 40), 0..4);
        assert_eq!(visible_rows(10, 5, 10, 40), 3..7);
        assert_eq!(visible_rows(10, 9, 10, 40), 6..10);
        // a panel with room for less than one row still draws the selection
        assert_eq!(visible_rows(10, 7, 10, 0), 7..8);
        assert_eq!(visible_rows(3, 2, 10, 400), 0..3);
    }
}
