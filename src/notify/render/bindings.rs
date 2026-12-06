use std::ops::Range;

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
const CATEGORY_GAP: i32 = 8;
const PREFERRED_COLUMN_WIDTH: i32 = 440;
const MAX_WIDTH_SHARE: f64 = 0.9;
const MAX_HEIGHT_SHARE: f64 = 0.85;
const TRIGGER_SHARE: f64 = 0.45;
const MAX_RASTER_SCALE: i32 = 4;
const PLAIN_LABEL_ALPHA: f64 = 0.68;
const FOOTER_ALPHA: f64 = 0.6;

/// rasterizes the bindings list in the area left by the error bar
pub(crate) fn render_bindings(
    content: &BindingsContent,
    style: &BindingsOverlayConfig,
    output: IndicatorOutputSpec,
) -> Result<RenderedOverlay, String> {
    validate_output(&output.output)?;
    let output = output.available();
    let panel = measure(content, style, output.size, output.scale)?;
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
    paint(&context, style, &panel)?;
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
        location: place(output.location, output.size, logical),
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
    column_width: i32,
    trigger_width: i32,
    row_height: i32,
    title: Layout,
    groups: Vec<MeasuredGroup>,
    placements: Vec<GroupPlacement>,
    footer: Option<Layout>,
}

struct MeasuredGroup {
    heading: Option<MeasuredHeading>,
    rows: Vec<(Layout, Layout, bool)>,
}

struct MeasuredHeading {
    layout: Layout,
    height: i32,
}

struct GroupPlacement {
    group: usize,
    column: usize,
    top: i32,
    rows: Range<usize>,
}

fn fit_columns(
    groups: &[MeasuredGroup],
    columns: usize,
    maximum: i32,
    row_height: i32,
    category_gap: i32,
) -> (usize, Vec<GroupPlacement>) {
    let (mut column, mut top, mut shown) = (0, 0, 0);
    let mut placements = Vec::new();
    for (group_index, group) in groups.iter().enumerate() {
        let heading = group.heading.as_ref().map_or(0, |heading| heading.height);
        let mut start = 0;
        while start < group.rows.len() {
            let mut gap = if heading > 0 && top > 0 {
                category_gap
            } else {
                0
            };
            if maximum - top < gap + heading + row_height {
                column += 1;
                top = 0;
                gap = 0;
            }
            if column == columns || maximum < heading + row_height {
                return (shown, placements);
            }
            let available = (maximum - top - gap - heading) / row_height;
            let count = (available as usize).min(group.rows.len() - start);
            placements.push(GroupPlacement {
                group: group_index,
                column,
                top: top + gap,
                rows: start..start + count,
            });
            top += gap + heading + count as i32 * row_height;
            shown += count;
            start += count;
        }
    }
    (shown, placements)
}

fn pack_columns(
    groups: &[MeasuredGroup],
    columns: usize,
    maximum: i32,
    row_height: i32,
    category_gap: i32,
    footer_height: i32,
    total_rows: usize,
) -> (i32, bool, Vec<GroupPlacement>) {
    let fit = |height| fit_columns(groups, columns, height, row_height, category_gap);
    let mut high = maximum.max(0);
    let needs_footer = fit(high).0 < total_rows;
    let show_footer = needs_footer && maximum >= footer_height;
    if show_footer {
        high -= footer_height;
    }
    let shown = fit(high).0;
    let mut low = shown.div_ceil(columns) as i32 * row_height;
    while low < high {
        let mid = low + (high - low) / 2;
        if fit(mid).0 < shown {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let (_, placements) = fit(low);
    (low, show_footer, placements)
}

fn measure(
    content: &BindingsContent,
    style: &BindingsOverlayConfig,
    area: Size<i32, Logical>,
    output_scale: f64,
) -> Result<MeasuredPanel, String> {
    let scale = output_scale.ceil().clamp(1.0, f64::from(MAX_RASTER_SCALE)) as i32;
    let total_rows = content.row_count();
    let columns = usize::from(style.columns()).min(total_rows).max(1);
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
    let heading_font = weighted_resized_font(&base, Weight::Bold, 1.10);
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
        .groups
        .iter()
        .flat_map(|group| &group.rows)
        .map(|row| {
            line(&row.trigger, &trigger_font, trigger_cap)
                .pixel_size()
                .0
        })
        .max()
        .unwrap_or(scale)
        .clamp(scale, trigger_cap);
    let label_width = (column_width - trigger_width - CELL_GAP * scale).max(scale);
    let line_padding = ROW_PADDING * 2 * scale;
    let mut line_height = 1;
    let groups = content
        .groups
        .iter()
        .map(|group| {
            let heading = group.heading.as_deref().map(|heading| {
                let layout = line(heading, &heading_font, column_width);
                let height = layout.pixel_size().1.max(1).saturating_add(line_padding);
                MeasuredHeading { layout, height }
            });
            let rows = group
                .rows
                .iter()
                .map(|row| {
                    let trigger = line(&row.trigger, &trigger_font, trigger_width);
                    let label = line(&row.label, &label_font, label_width);
                    line_height = line_height
                        .max(trigger.pixel_size().1)
                        .max(label.pixel_size().1);
                    (trigger, label, row.described)
                })
                .collect();
            MeasuredGroup { heading, rows }
        })
        .collect::<Vec<_>>();
    let row_height = line_height.saturating_add(line_padding);

    let maximum_height = ((f64::from(area.h) * MAX_HEIGHT_SHARE) as i32)
        .max(1)
        .saturating_mul(scale);
    let fixed = PADDING * 2 * scale + title.pixel_size().1.max(1) + TITLE_GAP * scale;
    let footer_probe = line(
        "+0 more · sweets msg binds lists them all",
        &label_font,
        inner,
    );
    let footer_height = footer_probe.pixel_size().1.max(1) + TITLE_GAP * scale;
    let (body_height, show_footer, placements) = pack_columns(
        &groups,
        columns,
        maximum_height - fixed,
        row_height,
        CATEGORY_GAP * scale,
        footer_height,
        total_rows,
    );
    let footer = show_footer.then(|| {
        let shown = placements
            .iter()
            .map(|placement| placement.rows.len())
            .sum::<usize>();
        line(
            &format!(
                "+{} more · sweets msg binds lists them all",
                total_rows - shown
            ),
            &label_font,
            inner,
        )
    });
    let height =
        (fixed + body_height + if show_footer { footer_height } else { 0 }).min(maximum_height);
    Ok(MeasuredPanel {
        scale,
        width,
        height,
        column_width,
        trigger_width,
        row_height,
        title,
        groups,
        placements,
        footer,
    })
}

fn paint(
    context: &Context,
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
    for placement in &panel.placements {
        let group = &panel.groups[placement.group];
        let x = left + column_pitch * placement.column as i32;
        let mut y = top + placement.top + ROW_PADDING * scale;
        if let Some(heading) = &group.heading {
            show(
                context,
                &heading.layout,
                x,
                y,
                style.category_color().channels(),
                1.0,
            );
            y += heading.height;
        }
        let label_x = x + panel.trigger_width + CELL_GAP * scale;
        for (trigger, label, described) in &group.rows[placement.rows.clone()] {
            show(context, trigger, x, y, style.accent().channels(), 1.0);
            let alpha = if *described { 1.0 } else { PLAIN_LABEL_ALPHA };
            show(context, label, label_x, y, style.text().channels(), alpha);
            y += panel.row_height;
        }
    }

    if let Some(footer) = &panel.footer {
        let y = panel.height - PADDING * scale - footer.pixel_size().1.max(1);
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

/// centers the panel in the available output area
fn place(
    origin: Point<i32, Logical>,
    output: Size<i32, Logical>,
    panel: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let x = ((output.w - panel.w) / 2).max(0);
    let y = ((output.h - panel.h) / 2).max(0);
    origin + Point::from((x, y.clamp(0, (output.h - panel.h).max(0))))
}

#[cfg(test)]
mod tests {
    use pangocairo::pango::{Context, Layout};
    use smithay::utils::{Point, Size};

    use super::{MeasuredGroup, MeasuredHeading, fit_columns, render_bindings};
    use crate::notify::{
        BindingsContent,
        bindings::{BindingsGroup, BindingsRow},
        worker::{IndicatorOutputSpec, OutputSpec},
    };

    #[test]
    fn a_category_gap_uses_column_space_and_disappears_at_the_top() {
        let layout = Layout::new(&Context::new());
        let groups = [0, 1].map(|_| MeasuredGroup {
            heading: Some(MeasuredHeading {
                layout: layout.clone(),
                height: 12,
            }),
            rows: vec![(layout.clone(), layout.clone(), false)],
        });

        let (_, same_column) = fit_columns(&groups, 2, 52, 10, 8);
        assert_eq!((same_column[1].column, same_column[1].top), (0, 30));
        let (_, next_column) = fit_columns(&groups, 2, 51, 10, 8);
        assert_eq!((next_column[1].column, next_column[1].top), (1, 0));
    }

    #[test]
    fn a_full_set_stays_inside_the_area_left_by_either_bar_edge() {
        let content = BindingsContent {
            mode: None,
            groups: vec![BindingsGroup {
                heading: Some("Workspace navigation".to_owned()),
                rows: (0..256)
                    .map(|index| BindingsRow {
                        trigger: format!("SUPER+SHIFT+F{index}"),
                        label: "a description long enough to need ellipsizing ".repeat(4),
                        described: index % 2 == 0,
                    })
                    .collect(),
            }],
        };
        let origin = Point::from((1920, 0));
        let output = Size::from((1280, 720));
        for (top, bottom) in [(120, 0), (0, 120)] {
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
                    top_inset: top,
                    bottom_inset: bottom,
                },
            )
            .expect("a full binding set should rasterize");

            assert_eq!(rendered.buffer_scale, 2);
            let height = rendered.pixel_size.h / rendered.buffer_scale;
            let width = rendered.pixel_size.w / rendered.buffer_scale;
            assert!(
                rendered.location.y >= origin.y + top,
                "{:?}",
                rendered.location
            );
            assert!(rendered.location.y + height <= origin.y + output.h - bottom);
            assert!(rendered.location.x >= origin.x);
            assert!(rendered.location.x + width <= origin.x + output.w);
        }
    }
}
