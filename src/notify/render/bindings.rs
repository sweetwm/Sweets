use pangocairo::{
    cairo::{Context, Format, ImageSurface, Operator},
    pango::{EllipsizeMode, Layout, Weight},
};
use smithay::utils::{Logical, Point, Size};
use sweets_config::BindingsOverlayConfig;

use super::{
    layout::{scaled_font, single_line_layout, weighted_resized_font},
    mode::logical_extent,
    set_source, show, validate_allocation, validate_output,
};
use crate::notify::{
    BindingsContent,
    worker::{IndicatorOutputSpec, RenderedOverlay},
};

const PADDING: i32 = 18;
const TITLE_GAP: i32 = 12;
const COLUMN_GAP: i32 = 28;
const CELL_GAP: i32 = 14;
const ROW_PADDING: i32 = 3;
const PREFERRED_COLUMN_WIDTH: i32 = 440;
const MAX_WIDTH_SHARE: f64 = 0.9;
const MAX_HEIGHT_SHARE: f64 = 0.85;
const TRIGGER_SHARE: f64 = 0.45;
const MAX_RASTER_SCALE: i32 = 4;
const PLAIN_LABEL_ALPHA: f64 = 0.68;
const FOOTER_ALPHA: f64 = 0.6;

/// rasterizes the bindings list for one output, centered in the area below
/// whatever the config-error bar occupies
pub(crate) fn render_bindings(
    content: &BindingsContent,
    style: &BindingsOverlayConfig,
    output: IndicatorOutputSpec,
) -> Result<RenderedOverlay, String> {
    let IndicatorOutputSpec { output, top_inset } = output;
    validate_output(&output)?;
    let area = Size::<i32, Logical>::from((
        output.size.w,
        (output.size.h - top_inset.clamp(0, output.size.h)).max(1),
    ));
    let panel = measure(content, style, area, output.scale)?;
    validate_allocation(panel.width, panel.height, &output.name)?;

    let surface =
        ImageSurface::create(Format::ARgb32, panel.width, panel.height).map_err(|error| {
            format!(
                "creating bindings overlay surface for {}: {error}",
                output.name
            )
        })?;
    let context = Context::new(&surface).map_err(|error| {
        format!(
            "creating bindings overlay context for {}: {error}",
            output.name
        )
    })?;
    paint(&context, content, style, &panel)?;
    drop(context);
    surface.flush();
    let pixels = surface
        .take_data()
        .map_err(|error| {
            format!(
                "reading bindings overlay pixels for {}: {error}",
                output.name
            )
        })?
        .to_vec();

    let logical = Size::<i32, Logical>::from((
        logical_extent(panel.width, panel.scale),
        logical_extent(panel.height, panel.scale),
    ));
    Ok(RenderedOverlay {
        output_name: output.name,
        location: place(output.location, output.size, top_inset, logical),
        pixel_size: Size::from((panel.width, panel.height)),
        buffer_scale: panel.scale,
        pixels,
    })
}

/// physical extent of the panel and the rows it has room for
struct MeasuredPanel {
    scale: i32,
    width: i32,
    height: i32,
    columns: usize,
    column_width: i32,
    trigger_width: i32,
    row_height: i32,
    rows_per_column: usize,
    title: Layout,
    rows: Vec<(Layout, Layout)>,
    footer: Option<Layout>,
}

fn measure(
    content: &BindingsContent,
    style: &BindingsOverlayConfig,
    area: Size<i32, Logical>,
    output_scale: f64,
) -> Result<MeasuredPanel, String> {
    let scale = output_scale.ceil().clamp(1.0, f64::from(MAX_RASTER_SCALE)) as i32;
    let columns = usize::from(style.columns()).min(content.rows.len()).max(1);
    let gaps = COLUMN_GAP * (columns as i32 - 1);
    let preferred = PREFERRED_COLUMN_WIDTH * columns as i32 + gaps + PADDING * 2;
    let maximum = ((f64::from(area.w) * MAX_WIDTH_SHARE) as i32).max(1);
    let width = preferred.min(maximum).max(1).saturating_mul(scale);
    let inner = (width - (PADDING * 2 + gaps) * scale).max(scale);
    let column_width = (inner / columns as i32).max(scale);
    let trigger_cap = ((f64::from(column_width) * TRIGGER_SHARE) as i32).max(scale);

    let surface = ImageSurface::create(Format::ARgb32, 1, 1)
        .map_err(|error| format!("creating bindings overlay measurement surface: {error}"))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating bindings overlay measurement context: {error}"))?;
    let base = scaled_font(style.font(), scale);
    let title_font = weighted_resized_font(&base, Weight::Bold, 1.15);
    let trigger_font = weighted_resized_font(&base, Weight::Bold, 1.0);
    let label_font = weighted_resized_font(&base, Weight::Normal, 1.0);
    let line = |text: &str, font, width| {
        single_line_layout(&context, text, font, width, EllipsizeMode::End)
    };

    let title_text = match &content.mode {
        Some(mode) => format!("Bindings · {mode}"),
        None => "Bindings".to_owned(),
    };
    let title = line(&title_text, &title_font, inner);
    let trigger_width = content
        .rows
        .iter()
        .map(|row| {
            line(&row.trigger, &trigger_font, trigger_cap)
                .pixel_size()
                .0
        })
        .max()
        .unwrap_or(scale)
        .clamp(scale, trigger_cap);
    let label_width = (column_width - trigger_width - CELL_GAP * scale).max(scale);
    let mut rows = content
        .rows
        .iter()
        .map(|row| {
            (
                line(&row.trigger, &trigger_font, trigger_width),
                line(&row.label, &label_font, label_width),
            )
        })
        .collect::<Vec<_>>();
    let row_height = rows
        .iter()
        .map(|(trigger, label)| trigger.pixel_size().1.max(label.pixel_size().1))
        .max()
        .unwrap_or(scale)
        .max(1)
        .saturating_add(ROW_PADDING * 2 * scale);

    let title_height = title.pixel_size().1.max(1);
    let maximum_height = ((f64::from(area.h) * MAX_HEIGHT_SHARE) as i32)
        .max(1)
        .saturating_mul(scale);
    let fixed = PADDING * 2 * scale + title_height + TITLE_GAP * scale;
    let fits = |available: i32| (available / row_height).max(1) as usize * columns;
    let mut footer = None;
    if rows.len() > fits(maximum_height - fixed) {
        let probe = line("+0 more", &label_font, inner);
        let reserved = probe.pixel_size().1.max(1) + TITLE_GAP * scale;
        let shown = fits(maximum_height - fixed - reserved);
        let hidden = rows.len() - shown;
        rows.truncate(shown);
        footer = Some(line(
            &format!("+{hidden} more · sweets msg binds lists them all"),
            &label_font,
            inner,
        ));
    }
    let rows_per_column = rows.len().div_ceil(columns).max(1);
    let footer_height = footer
        .as_ref()
        .map_or(0, |footer| footer.pixel_size().1.max(1) + TITLE_GAP * scale);
    let height = fixed + row_height * rows_per_column as i32 + footer_height;
    Ok(MeasuredPanel {
        scale,
        width,
        height,
        columns,
        column_width,
        trigger_width,
        row_height,
        rows_per_column,
        title,
        rows,
        footer,
    })
}

fn paint(
    context: &Context,
    content: &BindingsContent,
    style: &BindingsOverlayConfig,
    panel: &MeasuredPanel,
) -> Result<(), String> {
    context.set_operator(Operator::Source);
    set_source(context, style.background().channels(), 1.0);
    context
        .paint()
        .map_err(|error| format!("painting the bindings overlay background: {error}"))?;
    context.set_operator(Operator::Over);

    let scale = panel.scale;
    let left = PADDING * scale;
    let mut top = PADDING * scale;
    show(
        context,
        &panel.title,
        left,
        top,
        style.accent().channels(),
        1.0,
    );
    top += panel.title.pixel_size().1.max(1) + TITLE_GAP * scale;

    let column_pitch = panel.column_width + COLUMN_GAP * scale;
    for (index, (trigger, label)) in panel.rows.iter().enumerate() {
        let column = (index / panel.rows_per_column).min(panel.columns - 1);
        let row = index % panel.rows_per_column;
        let x = left + column_pitch * column as i32;
        let y = top + panel.row_height * row as i32 + ROW_PADDING * scale;
        show(context, trigger, x, y, style.accent().channels(), 1.0);
        let alpha = if content.rows[index].described {
            1.0
        } else {
            PLAIN_LABEL_ALPHA
        };
        let label_x = x + panel.trigger_width + CELL_GAP * scale;
        show(context, label, label_x, y, style.text().channels(), alpha);
    }

    if let Some(footer) = &panel.footer {
        let y = top + panel.row_height * panel.rows_per_column as i32 + TITLE_GAP * scale;
        show(
            context,
            footer,
            left,
            y,
            style.text().channels(),
            FOOTER_ALPHA,
        );
    }
    Ok(())
}

/// centers the panel in the part of the output below the config-error bar
fn place(
    origin: Point<i32, Logical>,
    output: Size<i32, Logical>,
    top_inset: i32,
    panel: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let inset = top_inset.clamp(0, output.h);
    let x = ((output.w - panel.w) / 2).max(0);
    let y = inset + ((output.h - inset - panel.h) / 2).max(0);
    origin + Point::from((x, y.clamp(0, (output.h - panel.h).max(0))))
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Point, Size};

    use super::render_bindings;
    use crate::notify::{
        BindingsContent,
        bindings::BindingsRow,
        worker::{IndicatorOutputSpec, OutputSpec},
    };

    #[test]
    fn a_full_set_stays_inside_the_area_below_the_error_bar() {
        let content = BindingsContent {
            mode: None,
            rows: (0..256)
                .map(|index| BindingsRow {
                    trigger: format!("SUPER+SHIFT+F{index}"),
                    label: "a description long enough to need ellipsizing ".repeat(4),
                    described: index % 2 == 0,
                })
                .collect(),
        };
        let origin = Point::from((1920, 0));
        let output = Size::from((1280, 720));
        let rendered = render_bindings(
            &content,
            &sweets_config::BindingsOverlayConfig::default(),
            IndicatorOutputSpec {
                output: OutputSpec {
                    name: "HL-2".to_owned(),
                    location: origin,
                    size: output,
                    scale: 1.5,
                },
                top_inset: 120,
            },
        )
        .expect("a full binding set should rasterize");

        assert_eq!(rendered.buffer_scale, 2);
        let height = rendered.pixel_size.h / rendered.buffer_scale;
        let width = rendered.pixel_size.w / rendered.buffer_scale;
        assert!(
            rendered.location.y >= origin.y + 120,
            "{:?}",
            rendered.location
        );
        assert!(rendered.location.y + height <= origin.y + output.h);
        assert!(rendered.location.x >= origin.x);
        assert!(rendered.location.x + width <= origin.x + output.w);
    }
}
