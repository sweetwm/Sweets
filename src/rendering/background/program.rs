use smithay::{
    backend::renderer::gles::{GlesPixelProgram, GlesRenderer, Uniform, UniformName, UniformType},
    utils::{Logical, Size},
};
use sweets_config::{Background, BackgroundBase};

const BLOB_COLORS: [&str; Background::MAX_BLOBS] = [
    "blob_color[0]",
    "blob_color[1]",
    "blob_color[2]",
    "blob_color[3]",
    "blob_color[4]",
    "blob_color[5]",
    "blob_color[6]",
    "blob_color[7]",
];
const BLOB_GEOMETRY: [&str; Background::MAX_BLOBS] = [
    "blob_geometry[0]",
    "blob_geometry[1]",
    "blob_geometry[2]",
    "blob_geometry[3]",
    "blob_geometry[4]",
    "blob_geometry[5]",
    "blob_geometry[6]",
    "blob_geometry[7]",
];

struct CachedProgram(Option<GlesPixelProgram>);

pub(super) fn get(renderer: &mut GlesRenderer) -> Option<GlesPixelProgram> {
    if let Some(cached) = renderer.egl_context().user_data().get::<CachedProgram>() {
        return cached.0.clone();
    }
    let uniforms = [
        UniformName::new("base_mode", UniformType::_1f),
        UniformName::new("top_left", UniformType::_4f),
        UniformName::new("top_right", UniformType::_4f),
        UniformName::new("bottom_left", UniformType::_4f),
        UniformName::new("bottom_right", UniformType::_4f),
        UniformName::new("radial_geometry", UniformType::_3f),
        UniformName::new("output_size", UniformType::_2f),
        UniformName::new("physical_size", UniformType::_2f),
        UniformName::new("blob_count", UniformType::_1f),
    ]
    .into_iter()
    .chain(BLOB_COLORS.map(|name| UniformName::new(name, UniformType::_4f)))
    .chain(BLOB_GEOMETRY.map(|name| UniformName::new(name, UniformType::_3f)))
    .collect::<Vec<_>>();
    let compiled = renderer.compile_custom_pixel_shader(include_str!("background.frag"), &uniforms)
        .map_err(|error| tracing::warn!(%error, "generated backgrounds use their fallback colour after shader compilation failed"))
        .ok();
    renderer
        .egl_context()
        .user_data()
        .insert_if_missing(|| CachedProgram(compiled.clone()));
    compiled
}

pub(super) fn uniforms(
    paint: &Background,
    size: Size<i32, Logical>,
    scale: f64,
) -> Vec<Uniform<'static>> {
    let (mode, colors, radial) = match paint.base() {
        BackgroundBase::Solid(color) => (0.0, [*color; 4], [0.5, 0.5, 1.0]),
        BackgroundBase::Gradient(colors) => (1.0, *colors, [0.5, 0.5, 1.0]),
        BackgroundBase::Radial(radial) => {
            let (x, y) = radial.position();
            (
                2.0,
                [radial.center(), radial.edge(), radial.edge(), radial.edge()],
                [
                    f32::from(x) / 100.0,
                    f32::from(y) / 100.0,
                    f32::from(radial.radius()) / 100.0,
                ],
            )
        }
    };
    let physical: Size<i32, smithay::utils::Physical> = size.to_physical_precise_round(scale);
    let mut uniforms = vec![
        Uniform::new("base_mode", mode),
        Uniform::new("top_left", colors[0].as_f32()),
        Uniform::new("top_right", colors[1].as_f32()),
        Uniform::new("bottom_left", colors[2].as_f32()),
        Uniform::new("bottom_right", colors[3].as_f32()),
        Uniform::new("radial_geometry", radial),
        Uniform::new("output_size", [size.w as f32, size.h as f32]),
        Uniform::new("physical_size", [physical.w as f32, physical.h as f32]),
        Uniform::new("blob_count", paint.blobs().len() as f32),
    ];
    for ((blob, color_name), geometry_name) in
        paint.blobs().iter().zip(BLOB_COLORS).zip(BLOB_GEOMETRY)
    {
        let (x, y) = blob.position();
        let [r, g, b, a] = blob.color().as_f32();
        let color =
            [r * a, g * a, b * a, a].map(|channel| channel * f32::from(blob.opacity()) / 100.0);
        uniforms.push(Uniform::new(color_name, color));
        uniforms.push(Uniform::new(
            geometry_name,
            [
                f32::from(x) / 100.0,
                f32::from(y) / 100.0,
                f32::from(blob.radius()) / 100.0,
            ],
        ));
    }
    uniforms
}
