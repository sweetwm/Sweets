use pangocairo::{
    cairo::Context,
    pango::{Alignment, EllipsizeMode, FontDescription, Layout, Weight},
};
use sweets_config::RecentWindowsConfig;

use super::super::super::{
    layout::{scaled_font, single_line_layout, weighted_resized_font},
    mode::logical_extent,
};
use crate::notify::{SwitcherContent, SwitcherRow};

pub(super) struct Caption {
    pub(super) title: Layout,
    pub(super) app: Layout,
}

pub(super) struct Captions {
    pub(super) rows: Vec<Caption>,
    pub(super) height: i32,
    pub(super) title_height: i32,
}

pub(super) fn captions(
    context: &Context,
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    scale: i32,
    width: i32,
) -> Captions {
    let font = scaled_font(style.font(), scale);
    let title_font = weighted_resized_font(&font, Weight::Bold, 1.0);
    let app_font = weighted_resized_font(&font, Weight::Normal, 0.82);
    let rows = content
        .rows
        .iter()
        .map(|row| Caption {
            title: line(
                context,
                if row.title.is_empty() {
                    identity(row)
                } else {
                    &row.title
                },
                &title_font,
                width,
            ),
            app: line(
                context,
                if row.app_id.is_empty() {
                    " "
                } else {
                    &row.app_id
                },
                &app_font,
                width,
            ),
        })
        .collect::<Vec<_>>();
    let title_height = rows
        .iter()
        .map(|caption| caption.title.pixel_size().1)
        .max()
        .unwrap_or(scale);
    let app_height = rows
        .iter()
        .map(|caption| caption.app.pixel_size().1)
        .max()
        .unwrap_or(scale);
    Captions {
        rows,
        height: logical_extent(title_height, scale) + logical_extent(app_height, scale),
        title_height: logical_extent(title_height, scale),
    }
}

pub(super) fn labels(
    context: &Context,
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    scale: i32,
    width: i32,
    icon_edge: i32,
) -> Vec<Layout> {
    let font = weighted_resized_font(
        &scaled_font(style.font(), scale),
        Weight::Bold,
        if style.icon_size() == 0 {
            1.0
        } else {
            (f64::from(icon_edge) / 32.0).clamp(1.0, 4.0)
        },
    );
    content
        .rows
        .iter()
        .map(|row| {
            let text = if style.icon_size() == 0 {
                identity(row).to_owned()
            } else {
                identity(row)
                    .chars()
                    .find(|ch| ch.is_alphanumeric())
                    .map(|ch| ch.to_uppercase().collect())
                    .unwrap_or_else(|| "?".to_owned())
            };
            line(context, &text, &font, width)
        })
        .collect()
}

fn line(context: &Context, text: &str, font: &FontDescription, width: i32) -> Layout {
    let layout = single_line_layout(context, text, font, width, EllipsizeMode::End);
    layout.set_alignment(Alignment::Center);
    layout
}

fn identity(row: &SwitcherRow) -> &str {
    if !row.app_id.is_empty() {
        &row.app_id
    } else if !row.title.is_empty() {
        &row.title
    } else {
        "?"
    }
}
