use std::{collections::BTreeSet, error::Error, fmt::Write as _, path::Path};

use crate::{
    desktop::{CycleDirection, DesktopState, OutputDescriptor, OutputIdentity, ViewId},
    layout::{LayoutBorder, LayoutGaps, LayoutKind, LayoutRect, MasterPosition, MasterRatio},
};

use super::resize::{ResizeContentPath, ResizeGeometry, resize_content_path};

const LAB_BOUNDS: LayoutRect = LayoutRect {
    location: (0, 0),
    size: (1200, 900),
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Admission {
    NoAction,
    NoChange,
    Move,
    CoveringResize,
    OpposingAxis,
    Topology,
}

impl Admission {
    const fn code(self) -> &'static str {
        match self {
            Self::NoAction => "X",
            Self::NoChange => "N",
            Self::Move => "M",
            Self::CoveringResize => "R",
            Self::OpposingAxis => "O",
            Self::Topology => "T",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    id: ViewId,
    outer: LayoutRect,
    content: LayoutRect,
    visible: bool,
}

fn desktop(
    layout: LayoutKind,
    master_position: MasterPosition,
    view_count: usize,
) -> (DesktopState, Vec<ViewId>) {
    let mut desktop = DesktopState::new(
        layout,
        MasterRatio::default(),
        master_position,
        LayoutGaps::new(8, 8, false),
        LayoutBorder::default(),
        sweets_config::WorkspaceMode::default(),
    );
    desktop.sync_outputs(vec![OutputDescriptor::new(
        OutputIdentity::new("phase10-lab", "Sweets", "diagnostic", "slice0"),
        "phase10-lab".to_owned(),
        LAB_BOUNDS,
    )]);

    let mut views = Vec::with_capacity(view_count);
    for _ in 0..view_count {
        let Some(id) = desktop.create_view(false) else {
            panic!("diagnostic view identity must remain in range");
        };
        assert!(desktop.map_view(id));
        views.push(id);
    }
    (desktop, views)
}

fn slots(desktop: &DesktopState, views: &[ViewId]) -> Vec<Slot> {
    views
        .iter()
        .filter_map(|id| {
            Some(Slot {
                id: *id,
                outer: desktop.target(*id)?,
                content: desktop.content_target(*id)?,
                visible: desktop.is_visible(*id),
            })
        })
        .collect()
}

fn classify(source: &[Slot], target: &[Slot]) -> Admission {
    let source_visible = source
        .iter()
        .filter(|slot| slot.visible)
        .map(|slot| slot.id)
        .collect::<Vec<_>>();
    let target_visible = target
        .iter()
        .filter(|slot| slot.visible)
        .map(|slot| slot.id)
        .collect::<Vec<_>>();
    if source_visible != target_visible {
        return Admission::Topology;
    }

    let mut moved = false;
    let mut resized = false;
    for id in source_visible {
        let Some(source) = source.iter().find(|slot| slot.id == id) else {
            return Admission::Topology;
        };
        let Some(target) = target.iter().find(|slot| slot.id == id) else {
            return Admission::Topology;
        };
        if source.outer == target.outer && source.content == target.content {
            continue;
        }
        if source.outer.size == target.outer.size && source.content.size == target.content.size {
            moved = true;
            continue;
        }

        resized = true;
        if matches!(
            resize_content_path(
                ResizeGeometry {
                    outer: source.outer,
                    content: source.content,
                },
                ResizeGeometry {
                    outer: target.outer,
                    content: target.content,
                },
            ),
            ResizeContentPath::Mixed(_)
        ) {
            return Admission::OpposingAxis;
        }
    }

    if resized {
        Admission::CoveringResize
    } else if moved {
        Admission::Move
    } else {
        Admission::NoChange
    }
}

fn layout_change(
    source_layout: LayoutKind,
    target_layout: LayoutKind,
    view_count: usize,
    focused_index: usize,
) -> Admission {
    let (mut desktop, views) = desktop(source_layout, MasterPosition::Left, view_count);
    if let Some(focused) = views.get(focused_index) {
        let _changed = desktop.focus(*focused);
    }
    let source = slots(&desktop, &views);
    if source_layout == target_layout {
        return Admission::NoAction;
    }
    assert!(desktop.set_layout(target_layout));
    classify(&source, &slots(&desktop, &views))
}

fn master_change(
    layout: LayoutKind,
    master_position: MasterPosition,
    direction: CycleDirection,
    view_count: usize,
    focused_index: usize,
) -> Admission {
    let (mut desktop, views) = desktop(layout, master_position, view_count);
    if let Some(focused) = views.get(focused_index) {
        let _changed = desktop.focus(*focused);
    }
    let source = slots(&desktop, &views);
    if !desktop.cycle_master_position(direction) {
        return Admission::NoAction;
    }
    classify(&source, &slots(&desktop, &views))
}

fn admission_set_for_layout_change(
    source: LayoutKind,
    target: LayoutKind,
    view_count: usize,
) -> BTreeSet<Admission> {
    let focus_count = view_count.max(1);
    (0..focus_count)
        .map(|focus| layout_change(source, target, view_count, focus))
        .collect()
}

fn set_code(admissions: &BTreeSet<Admission>) -> String {
    admissions
        .iter()
        .map(|admission| admission.code())
        .collect::<Vec<_>>()
        .join("/")
}

fn layout_matrix(view_count: usize) -> String {
    let mut output = String::new();
    let _ = write!(output, "| from \\ to |");
    for layout in LayoutKind::ALL {
        let _ = write!(output, " {} |", layout.name());
    }
    output.push_str("\n| --- |");
    for _ in LayoutKind::ALL {
        output.push_str(" --- |");
    }
    output.push('\n');

    for source in LayoutKind::ALL {
        let _ = write!(output, "| {} |", source.name());
        for target in LayoutKind::ALL {
            let admissions = admission_set_for_layout_change(source, target, view_count);
            let _ = write!(output, " {} |", set_code(&admissions));
        }
        output.push('\n');
    }
    output
}

fn master_matrix(view_count: usize) -> String {
    let positions = [
        MasterPosition::Left,
        MasterPosition::Top,
        MasterPosition::Right,
        MasterPosition::Bottom,
    ];
    let directions = [CycleDirection::Next, CycleDirection::Previous];
    let mut output = String::from(
        "| layout | left next | left previous | top next | top previous | right next | right previous | bottom next | bottom previous |\n",
    );
    output.push_str("| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for layout in LayoutKind::ALL {
        let _ = write!(output, "| {} |", layout.name());
        for position in positions {
            for direction in directions {
                let admissions = (0..view_count.max(1))
                    .map(|focus| master_change(layout, position, direction, view_count, focus))
                    .collect::<BTreeSet<_>>();
                let _ = write!(output, " {} |", set_code(&admissions));
            }
        }
        output.push('\n');
    }
    output
}

#[test]
fn phase10_pixel_policy_lab_pins_the_opposing_axis_boundary() {
    let source = ResizeGeometry {
        outer: LayoutRect::new((0, 0), (408, 808)),
        content: LayoutRect::new((4, 4), (400, 800)),
    };
    let target = ResizeGeometry {
        outer: LayoutRect::new((0, 0), (808, 408)),
        content: LayoutRect::new((4, 4), (800, 400)),
    };
    assert!(matches!(
        resize_content_path(source, target),
        ResizeContentPath::Mixed(_)
    ));

    let midpoint = (600_f64, 600_f64);
    let source_scale = (midpoint.0 / 400., midpoint.1 / 800.);
    let target_scale = (midpoint.0 / 800., midpoint.1 / 400.);
    assert_ne!(source_scale.0, source_scale.1);
    assert_ne!(target_scale.0, target_scale.1);

    let uniform_source_cover = source_scale.0.max(source_scale.1);
    assert_eq!(uniform_source_cover, 1.5);
    assert_eq!(
        (400. * uniform_source_cover, 800. * uniform_source_cover),
        (600., 1200.)
    );

    let intersection = ResizeGeometry {
        outer: LayoutRect::new((0, 0), (408, 408)),
        content: LayoutRect::new((4, 4), (400, 400)),
    };
    // The detour a mixed-axis resize now takes: each half is covered by one
    // endpoint's own frame, so neither is ever scaled to fill.
    assert!(!matches!(
        resize_content_path(source, intersection),
        ResizeContentPath::Mixed(_)
    ));
    assert!(!matches!(
        resize_content_path(intersection, target),
        ResizeContentPath::Mixed(_)
    ));

    for seam in 0..=1200_i32 {
        let outgoing = (seam, 1200);
        let incoming = (0, seam);
        let covered = outgoing.1 - outgoing.0 + incoming.1 - incoming.0;
        assert_eq!(covered, 1200);
        assert_eq!(incoming.1, outgoing.0);
    }
}

#[test]
fn phase10_layout_lab_covers_every_layout_focus_count_and_master_direction() {
    for view_count in 1..=8 {
        for source in LayoutKind::ALL {
            for target in LayoutKind::ALL {
                let admissions = admission_set_for_layout_change(source, target, view_count);
                assert!(!admissions.is_empty());
            }
            for position in [
                MasterPosition::Left,
                MasterPosition::Top,
                MasterPosition::Right,
                MasterPosition::Bottom,
            ] {
                for direction in [CycleDirection::Next, CycleDirection::Previous] {
                    for focus in 0..view_count.max(1) {
                        let _admission =
                            master_change(source, position, direction, view_count, focus);
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "diagnostic matrix and raster are generated explicitly for animation admission work"]
fn phase10_layout_admission_matrix_and_pixel_raster() -> Result<(), Box<dyn Error>> {
    println!("six-window layout admission matrix");
    println!("{}", layout_matrix(6));
    println!("six-window master-position admission matrix");
    println!("{}", master_matrix(6));
    println!(
        "pixel-policy panels: immediate-ready | two-stage source crop | paired wipe | uniform cover | Niri two-texture crossfade | anisotropic stretch"
    );

    println!("ordered layout-transition counts by mapped tiled window count");
    println!("| windows | N | M | R | O | T |");
    println!("| ---: | ---: | ---: | ---: | ---: | ---: |");
    for view_count in 1..=8 {
        let mut counts = [0_usize; 5];
        for source in LayoutKind::ALL {
            for target in LayoutKind::ALL {
                if source == target {
                    continue;
                }
                for admission in admission_set_for_layout_change(source, target, view_count) {
                    let index = match admission {
                        Admission::NoAction | Admission::NoChange => 0,
                        Admission::Move => 1,
                        Admission::CoveringResize => 2,
                        Admission::OpposingAxis => 3,
                        Admission::Topology => 4,
                    };
                    counts[index] = counts[index].saturating_add(1);
                }
            }
        }
        println!(
            "| {view_count} | {} | {} | {} | {} | {} |",
            counts[0], counts[1], counts[2], counts[3], counts[4]
        );
    }

    let path = Path::new("/tmp/sweets-phase10-slice0-pixel-policy.ppm");
    write_pixel_policy_raster(path)?;
    println!("pixel-policy raster: {}", path.display());
    Ok(())
}

#[derive(Clone, Copy)]
struct Pixel([f32; 3]);

impl Pixel {
    fn blend(self, top: Self, alpha: f32) -> Self {
        let alpha = alpha.clamp(0., 1.);
        Self(std::array::from_fn(|index| {
            self.0[index] * (1. - alpha) + top.0[index] * alpha
        }))
    }

    fn mix(self, other: Self, amount: f32) -> Self {
        self.blend(other, amount)
    }

    fn bytes(self) -> [u8; 3] {
        self.0
            .map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8)
    }
}

fn checker(x: usize, y: usize) -> Pixel {
    if (x / 12 + y / 12).is_multiple_of(2) {
        Pixel([0.13, 0.16, 0.20])
    } else {
        Pixel([0.33, 0.38, 0.44])
    }
}

fn blurred_checker(x: usize, y: usize) -> Pixel {
    let offsets = [(0_i32, 0_i32), (-8, 0), (8, 0), (0, -8), (0, 8)];
    let mut color = [0_f32; 3];
    for (offset_x, offset_y) in offsets {
        let sample = checker(
            x.saturating_add_signed(offset_x as isize),
            y.saturating_add_signed(offset_y as isize),
        );
        for (channel, value) in color.iter_mut().zip(sample.0) {
            *channel += value / offsets.len() as f32;
        }
    }
    Pixel(color)
}

fn window_pixel(size: (usize, usize), x: usize, y: usize, revision: usize) -> Pixel {
    let background = blurred_checker(x, y);
    let border = 5;
    let radius = 18_usize.min(size.0 / 2).min(size.1 / 2);
    let corner = |coordinate: usize, extent: usize| {
        if coordinate < radius {
            radius - coordinate
        } else if coordinate + radius >= extent {
            coordinate + radius + 1 - extent
        } else {
            0
        }
    };
    let corner_x = corner(x, size.0);
    let corner_y = corner(y, size.1);
    if corner_x > 0
        && corner_y > 0
        && corner_x.saturating_mul(corner_x) + corner_y.saturating_mul(corner_y)
            > radius.saturating_mul(radius)
    {
        return checker(x, y);
    }
    if x < border || y < border || x + border >= size.0 || y + border >= size.1 {
        return Pixel([0.72, 0.25, 0.95]);
    }

    // A translucent client body over a deliberately blurred background.
    let mut color = background.blend(Pixel([0.08, 0.09, 0.12]), 0.78);
    let line = (y.saturating_sub(18)) % 14;
    let run = (x.saturating_add(revision * 19)) % (48 + revision * 11);
    if y > 18 && line < 2 && run < 35 {
        color = color.blend(Pixel([0.63, 0.90, 0.92]), 0.82);
    }
    // A bright ordinary subsurface makes duplicate or detached sampling visible.
    if x > size.0 * 3 / 5 && x < size.0 * 9 / 10 && y > size.1 * 2 / 3 && y < size.1 * 9 / 10 {
        color = color.blend(Pixel([0.98, 0.64, 0.18]), 0.78);
    }
    color
}

fn sample_contained(
    source_size: (usize, usize),
    output_size: usize,
    x: usize,
    y: usize,
    revision: usize,
) -> Pixel {
    let scale =
        (output_size as f64 / source_size.0 as f64).min(output_size as f64 / source_size.1 as f64);
    let scaled = (
        (source_size.0 as f64 * scale).round() as usize,
        (source_size.1 as f64 * scale).round() as usize,
    );
    let offset = (
        output_size.saturating_sub(scaled.0) / 2,
        output_size.saturating_sub(scaled.1) / 2,
    );
    if x < offset.0 || y < offset.1 || x >= offset.0 + scaled.0 || y >= offset.1 + scaled.1 {
        return checker(x, y);
    }
    let source_x = ((x - offset.0) as f64 / scale).floor() as usize;
    let source_y = ((y - offset.1) as f64 / scale).floor() as usize;
    window_pixel(
        source_size,
        source_x.min(source_size.0 - 1),
        source_y.min(source_size.1 - 1),
        revision,
    )
}

fn sample_stretched(
    source_size: (usize, usize),
    output_size: usize,
    x: usize,
    y: usize,
    revision: usize,
) -> Pixel {
    let source_x = x.saturating_mul(source_size.0) / output_size;
    let source_y = y.saturating_mul(source_size.1) / output_size;
    window_pixel(
        source_size,
        source_x.min(source_size.0 - 1),
        source_y.min(source_size.1 - 1),
        revision,
    )
}

fn sample_uniform_cover(
    source_size: (usize, usize),
    output_size: usize,
    x: usize,
    y: usize,
    revision: usize,
) -> Pixel {
    let scale =
        (output_size as f64 / source_size.0 as f64).max(output_size as f64 / source_size.1 as f64);
    let scaled = (
        (source_size.0 as f64 * scale).round() as usize,
        (source_size.1 as f64 * scale).round() as usize,
    );
    let crop = (
        scaled.0.saturating_sub(output_size) / 2,
        scaled.1.saturating_sub(output_size) / 2,
    );
    let source_x = ((x + crop.0) as f64 / scale).floor() as usize;
    let source_y = ((y + crop.1) as f64 / scale).floor() as usize;
    window_pixel(
        source_size,
        source_x.min(source_size.0 - 1),
        source_y.min(source_size.1 - 1),
        revision,
    )
}

fn write_pixel_policy_raster(path: &Path) -> Result<(), Box<dyn Error>> {
    const PANEL: usize = 192;
    const GAP: usize = 8;
    const PANELS: usize = 6;
    let width = PANEL * PANELS + GAP * (PANELS - 1);
    let height = PANEL;
    let mut pixels = Vec::with_capacity(width * height);
    let source_size = (120, 200);
    let target_size = (200, 120);

    for y in 0..height {
        for x in 0..width {
            let panel = x / (PANEL + GAP);
            let local_x = x % (PANEL + GAP);
            let pixel = if panel >= PANELS || local_x >= PANEL {
                Pixel([0.02, 0.02, 0.025])
            } else {
                match panel {
                    0 => sample_contained(target_size, PANEL, local_x, y, 1),
                    1 => sample_uniform_cover(source_size, PANEL, local_x, y, 0),
                    2 if local_x < PANEL / 2 => {
                        sample_uniform_cover(source_size, PANEL, local_x, y, 0)
                    }
                    2 => sample_uniform_cover(target_size, PANEL, local_x, y, 1),
                    3 => sample_uniform_cover(source_size, PANEL, local_x, y, 0),
                    4 => sample_stretched(source_size, PANEL, local_x, y, 0)
                        .mix(sample_stretched(target_size, PANEL, local_x, y, 1), 0.5),
                    _ => sample_stretched(source_size, PANEL, local_x, y, 0),
                }
            };
            pixels.push(pixel.bytes());
        }
    }

    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    bytes.reserve(pixels.len() * 3);
    for pixel in pixels {
        bytes.extend_from_slice(&pixel);
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

#[test]
#[ignore = "original-resolution Slice 6 proof images are generated explicitly"]
fn phase10_slice6_flattened_slide_original_resolution_raster() -> Result<(), Box<dyn Error>> {
    let source = flattened_layout_layer(LayoutKind::Tile, MasterPosition::Left);
    let grid = flattened_layout_layer(LayoutKind::Grid, MasterPosition::Left);
    let top = flattened_layout_layer(LayoutKind::Tile, MasterPosition::Top);
    let width = LAB_BOUNDS.size.0 as usize;

    let images = [
        (
            "/tmp/sweets-phase10-slice6-tile-source.ppm",
            compose_live_scene(&source, width),
        ),
        (
            "/tmp/sweets-phase10-slice6-tile-grid-slide-25.ppm",
            flattened_slide(&source, &grid, width / 4),
        ),
        (
            "/tmp/sweets-phase10-slice6-tile-grid-slide-50.ppm",
            flattened_slide(&source, &grid, width / 2),
        ),
        (
            "/tmp/sweets-phase10-slice6-tile-grid-slide-75.ppm",
            flattened_slide(&source, &grid, width * 3 / 4),
        ),
        (
            "/tmp/sweets-phase10-slice6-grid-destination.ppm",
            compose_live_scene(&grid, width),
        ),
        (
            "/tmp/sweets-phase10-slice6-master-left-top-slide-50.ppm",
            flattened_slide(&source, &top, width / 2),
        ),
    ];

    for (path, pixels) in images {
        write_ppm(Path::new(path), LAB_BOUNDS.size, &pixels)?;
        println!("Slice 6 proof raster: {path}");
    }

    for (index, source_layout) in LayoutKind::ALL.iter().copied().enumerate() {
        let target_layout = LayoutKind::ALL[(index + 1) % LayoutKind::ALL.len()];
        let source = flattened_layout_layer(source_layout, MasterPosition::Left);
        let destination = flattened_layout_layer(target_layout, MasterPosition::Left);
        let path = format!(
            "/tmp/sweets-phase10-slice6-layout-{}-{}-slide-50.ppm",
            source_layout.name(),
            target_layout.name()
        );
        let pixels = flattened_slide(&source, &destination, width / 2);
        write_ppm(Path::new(&path), LAB_BOUNDS.size, &pixels)?;
        println!("Slice 6 layout-cycle proof raster: {path}");
    }

    let positions = [
        MasterPosition::Left,
        MasterPosition::Top,
        MasterPosition::Right,
        MasterPosition::Bottom,
    ];
    for (index, source_position) in positions.iter().copied().enumerate() {
        let target_position = positions[(index + 1) % positions.len()];
        let source = flattened_layout_layer(LayoutKind::Tile, source_position);
        let destination = flattened_layout_layer(LayoutKind::Tile, target_position);
        let path = format!(
            "/tmp/sweets-phase10-slice6-master-{:?}-{:?}-slide-50.ppm",
            source_position, target_position
        )
        .to_lowercase();
        let pixels = flattened_slide(&source, &destination, width / 2);
        write_ppm(Path::new(&path), LAB_BOUNDS.size, &pixels)?;
        println!("Slice 6 master-cycle proof raster: {path}");
    }
    Ok(())
}

fn flattened_layout_layer(layout: LayoutKind, master: MasterPosition) -> Vec<Pixel> {
    let (desktop, views) = desktop(layout, master, 6);
    let slots = slots(&desktop, &views);
    let width = LAB_BOUNDS.size.0 as usize;
    let height = LAB_BOUNDS.size.1 as usize;
    let mut pixels = Vec::with_capacity(width * height);

    for y in 0..height {
        for x in 0..width {
            let mut pixel = checker(x, y);
            for (revision, slot) in slots.iter().filter(|slot| slot.visible).enumerate() {
                let (outer_x, outer_y) = slot.outer.location;
                let (outer_w, outer_h) = slot.outer.size;
                let x_i32 = x as i32;
                let y_i32 = y as i32;
                if x_i32 < outer_x
                    || y_i32 < outer_y
                    || x_i32 >= outer_x.saturating_add(outer_w)
                    || y_i32 >= outer_y.saturating_add(outer_h)
                {
                    continue;
                }
                let local_x = (x_i32 - outer_x) as usize;
                let local_y = (y_i32 - outer_y) as usize;
                if let Some(window) = flattened_window_pixel(
                    (outer_w as usize, outer_h as usize),
                    (local_x, local_y),
                    (x, y),
                    revision,
                ) {
                    pixel = window;
                }
            }
            pixels.push(pixel);
        }
    }
    pixels
}

fn flattened_window_pixel(
    size: (usize, usize),
    local: (usize, usize),
    output: (usize, usize),
    revision: usize,
) -> Option<Pixel> {
    let (x, y) = local;
    let radius = 18_usize.min(size.0 / 2).min(size.1 / 2);
    let corner = |coordinate: usize, extent: usize| {
        if coordinate < radius {
            radius - coordinate
        } else if coordinate + radius >= extent {
            coordinate + radius + 1 - extent
        } else {
            0
        }
    };
    let corner_x = corner(x, size.0);
    let corner_y = corner(y, size.1);
    if corner_x > 0
        && corner_y > 0
        && corner_x.saturating_mul(corner_x) + corner_y.saturating_mul(corner_y)
            > radius.saturating_mul(radius)
    {
        return None;
    }
    let border = 5;
    if x < border || y < border || x + border >= size.0 || y + border >= size.1 {
        return Some(Pixel([0.72, 0.25, 0.95]));
    }

    // This is already-flattened translucent client content over its qualified
    // blurred lower scene. Re-compositing it over a live lower scene would
    // double the alpha, so the Slice 6 candidate treats this as an opaque
    // complete output pixel.
    let mut color = blurred_checker(output.0, output.1).blend(Pixel([0.08, 0.09, 0.12]), 0.78);
    let line = y.saturating_sub(20) % 14;
    let run = x.saturating_add(revision * 23) % (61 + revision * 7);
    if y > 20 && line < 2 && run < 42 {
        color = color.blend(Pixel([0.63, 0.90, 0.92]), 0.88);
    }
    if x > size.0 * 3 / 5 && x < size.0 * 9 / 10 && y > size.1 * 2 / 3 && y < size.1 * 9 / 10 {
        color = color.blend(Pixel([0.98, 0.64, 0.18]), 0.78);
    }
    Some(color)
}

fn flattened_slide(source: &[Pixel], destination: &[Pixel], seam: usize) -> Vec<Pixel> {
    let width = LAB_BOUNDS.size.0 as usize;
    let seam = seam.min(width);
    let selected = (0..source.len())
        .map(|index| {
            let x = index % width;
            let row = index / width;
            if x < seam {
                destination[row * width + x + width - seam]
            } else {
                source[row * width + x - seam]
            }
        })
        .collect::<Vec<_>>();
    compose_live_scene(&selected, width)
}

fn compose_live_scene(flattened: &[Pixel], width: usize) -> Vec<Pixel> {
    flattened
        .iter()
        .copied()
        .enumerate()
        .map(|(index, mut pixel)| {
            let x = index % width;
            let y = index / width;

            // A live translucent floating object remains above the flattened
            // layout pair and is intentionally identical in every frame.
            let float = (430..770).contains(&x) && (320..570).contains(&y);
            if float {
                let border = !(438..762).contains(&x) || !(328..562).contains(&y);
                pixel = if border {
                    Pixel([0.12, 0.86, 0.60])
                } else {
                    pixel.blend(Pixel([0.10, 0.12, 0.16]), 0.86)
                };
                if (350..352).contains(&y) && ((x + 17) % 53) < 36 {
                    pixel = pixel.blend(Pixel([0.92, 0.96, 0.98]), 0.92);
                }
            }

            // Upper layer and cursor markers must also stay outside the pair.
            if y < 24 {
                pixel = Pixel([0.04, 0.045, 0.06]);
            }
            if (995..1007).contains(&x) && (680..684).contains(&y)
                || (999..1003).contains(&x) && (676..688).contains(&y)
            {
                pixel = Pixel([1.0, 1.0, 1.0]);
            }
            pixel
        })
        .collect()
}

fn write_ppm(path: &Path, size: (i32, i32), pixels: &[Pixel]) -> Result<(), Box<dyn Error>> {
    let width = size.0 as usize;
    let height = size.1 as usize;
    assert_eq!(pixels.len(), width * height);
    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    bytes.reserve(pixels.len() * 3);
    for pixel in pixels {
        bytes.extend_from_slice(&pixel.bytes());
    }
    std::fs::write(path, bytes)?;
    Ok(())
}
