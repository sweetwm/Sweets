use smithay::{
    backend::renderer::gles::{Uniform, UniformName, UniformType},
    utils::{Physical, Rectangle},
};

use super::geometry::physical_rect_from_precise_rounded_edges;
use crate::shell::BorderFill;

const STOP_UNIFORMS: [[&str; 3]; BorderFill::MAX_STOPS] = [
    [
        "fill_stops[0]",
        "fill_linear_stops[0]",
        "fill_oklab_stops[0]",
    ],
    [
        "fill_stops[1]",
        "fill_linear_stops[1]",
        "fill_oklab_stops[1]",
    ],
    [
        "fill_stops[2]",
        "fill_linear_stops[2]",
        "fill_oklab_stops[2]",
    ],
    [
        "fill_stops[3]",
        "fill_linear_stops[3]",
        "fill_oklab_stops[3]",
    ],
    [
        "fill_stops[4]",
        "fill_linear_stops[4]",
        "fill_oklab_stops[4]",
    ],
    [
        "fill_stops[5]",
        "fill_linear_stops[5]",
        "fill_oklab_stops[5]",
    ],
    [
        "fill_stops[6]",
        "fill_linear_stops[6]",
        "fill_oklab_stops[6]",
    ],
    [
        "fill_stops[7]",
        "fill_linear_stops[7]",
        "fill_oklab_stops[7]",
    ],
];

pub(super) fn fill_uniform_names() -> impl Iterator<Item = UniformName<'static>> {
    STOP_UNIFORMS
        .into_iter()
        .flat_map(|[srgb, linear, oklab]| {
            [
                UniformName::new(srgb, UniformType::_4f),
                UniformName::new(linear, UniformType::_3f),
                UniformName::new(oklab, UniformType::_3f),
            ]
        })
        .chain([
            UniformName::new("fill_count", UniformType::_1f),
            UniformName::new("fill_axis", UniformType::_2f),
            UniformName::new("fill_spaces", UniformType::_2f),
            UniformName::new("fill_monitor", UniformType::_4f),
        ])
}

pub(super) fn fill_uniforms(
    fill: BorderFill,
    shape: Rectangle<i32, Physical>,
    scale: f64,
) -> impl Iterator<Item = Uniform<'static>> {
    let count = fill.stops().len();
    let [x, y] = fill.axis();
    let [linear_weight, oklab_weight] = fill.space_weights();
    STOP_UNIFORMS
        .into_iter()
        .take(count)
        .enumerate()
        .flat_map(move |(index, [srgb_name, linear_name, oklab_name])| {
            let stop = fill.stops()[index];
            let [linear, oklab] = encode_stop(stop, [linear_weight, oklab_weight]);
            [
                Some(Uniform::new(srgb_name, stop)),
                linear.map(|rgb| Uniform::new(linear_name, rgb)),
                oklab.map(|lab| Uniform::new(oklab_name, lab)),
            ]
            .into_iter()
            .flatten()
        })
        .chain([
            Uniform::new("fill_count", count as f32),
            Uniform::new("fill_axis", (x, y)),
            Uniform::new("fill_spaces", (linear_weight, oklab_weight)),
            Uniform::new(
                "fill_monitor",
                monitor_projection(fill, shape, scale, [x, y]),
            ),
        ])
}

fn monitor_projection(
    fill: BorderFill,
    shape: Rectangle<i32, Physical>,
    scale: f64,
    [x, y]: [f32; 2],
) -> [f32; 4] {
    let Some((frame, weight)) = fill.monitor_frame() else {
        return [0.0; 4];
    };
    let frame = physical_rect_from_precise_rounded_edges(frame.to_f64(), scale);
    let extent = frame.size.w as f32 * x.abs() + frame.size.h as f32 * y.abs();
    if extent <= 0.0 {
        return [0.0; 4];
    }
    let offset = shape.loc - frame.loc;
    let corner_x = if x < 0.0 { frame.size.w } else { 0 };
    let corner_y = if y < 0.0 { frame.size.h } else { 0 };
    let start = ((offset.x - corner_x) as f32 * x + (offset.y - corner_y) as f32 * y) / extent;
    [x / extent, y / extent, start, weight]
}

fn encode_stop(stop: [f32; 4], [linear, lab]: [f32; 2]) -> [Option<[f32; 3]>; 2] {
    let rgb = (linear > 0.0 || lab > 0.0).then(|| linear_stop(stop));
    [
        rgb.filter(|_| linear > 0.0),
        rgb.filter(|_| lab > 0.0)
            .map(|rgb| oklab_stop(rgb, stop[3])),
    ]
}

pub(crate) fn sample_gradient_segment(
    from: [f32; 4],
    to: [f32; 4],
    amount: f32,
    weights: [f32; 2],
) -> [f32; 4] {
    let mix = |from, to| from + (to - from) * amount;
    let srgb: [f32; 4] = std::array::from_fn(|index| mix(from[index], to[index]));
    let alpha = srgb[3];
    if weights == [0.0, 0.0] || alpha <= 0.0 {
        return srgb;
    }

    let encoded_from = encode_stop(from, weights);
    let encoded_to = encode_stop(to, weights);
    let srgb_weight = (1.0 - weights[0] - weights[1]).max(0.0);
    let mut color = [
        srgb[0] * srgb_weight,
        srgb[1] * srgb_weight,
        srgb[2] * srgb_weight,
        alpha,
    ];
    for (index, weight) in weights.into_iter().enumerate() {
        if let (Some(from), Some(to)) = (encoded_from[index], encoded_to[index]) {
            let mixed = std::array::from_fn(|channel| mix(from[channel], to[channel]) / alpha);
            let rgb = if index == 0 {
                mixed
            } else {
                oklab_to_linear(mixed)
            };
            for (dest, channel) in color.iter_mut().zip(rgb) {
                *dest += linear_to_srgb(channel) * (alpha * weight);
            }
        }
    }
    color
}

fn linear_to_srgb(channel: f32) -> f32 {
    let linear = channel.clamp(0.0, 1.0);
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_stop([r, g, b, alpha]: [f32; 4]) -> [f32; 3] {
    if alpha == 0.0 {
        return [0.0; 3];
    }
    [r, g, b].map(|channel| {
        let srgb = (channel / alpha).clamp(0.0, 1.0);
        let linear = if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        };
        linear * alpha
    })
}

// Oklab matrices from Björn Ottosson's color space definition.
fn oklab_stop(linear: [f32; 3], alpha: f32) -> [f32; 3] {
    if alpha == 0.0 {
        return [0.0; 3];
    }
    let [r, g, b] = linear.map(|channel| channel / alpha);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_99 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s) * alpha,
        (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s) * alpha,
        (0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s) * alpha,
    ]
}

fn oklab_to_linear([light, a, b]: [f32; 3]) -> [f32; 3] {
    let l = light + 0.396_337_78 * a + 0.215_803_76 * b;
    let m = light - 0.105_561_346 * a - 0.063_854_17 * b;
    let s = light - 0.089_484_18 * a - 1.291_485_5 * b;
    let [l, m, s] = [l, m, s].map(|component| component * component * component);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}
