use smithay::{
    backend::renderer::{Bind, ExportMem, element::solid::SolidColorBuffer},
    input::pointer::CursorImageStatus,
    utils::{Point, Rectangle},
};

use super::{CursorSnapshot, DisplayMode, HeadlessBackend, HeadlessOutputSpec, SceneElement};
use crate::{cursor::CursorThemeSnapshot, shell::SceneSolid};

fn pixels(backend: &mut HeadlessBackend, index: usize) -> Vec<u8> {
    let output = &mut backend.outputs[index];
    let framebuffer = backend
        .renderer
        .bind(&mut output.target)
        .expect("output target");
    let pixels = backend
        .renderer
        .copy_framebuffer(
            &framebuffer,
            Rectangle::from_size((output.physical_size.w, output.physical_size.h).into()),
            output.format,
        )
        .expect("output copy");
    backend
        .renderer
        .map_texture(&pixels)
        .expect("output pixels")
        .to_vec()
}

#[test]
fn damage_overlay_tints_only_display_damage_in_sdr_and_hdr() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if crate::rendering::surfaceless_renderer().is_none() {
        eprintln!("EGL surfaceless unavailable; damage overlay raster lab skipped");
        return;
    }
    let specs = [false, true].map(|hdr| HeadlessOutputSpec {
        name: if hdr { "TINT-HDR" } else { "TINT-SDR" }.to_owned(),
        size: (96, 72).into(),
        scale: sweets_config::MonitorScale::default(),
        internal: false,
        hdr,
        identity: Default::default(),
    });
    let mut backend = HeadlessBackend::new(&specs, sweets_config::Background::default(), None)
        .expect("headless backend");
    let cursor = CursorSnapshot {
        location: (0.0, 0.0).into(),
        image: CursorImageStatus::Hidden,
        theme: CursorThemeSnapshot::empty(),
        dnd_icon: None,
    };
    for (index, spec) in specs.iter().enumerate() {
        let name = &spec.name;
        backend
            .render(name, &[], &cursor, DisplayMode::Normal)
            .expect("baseline");
        let baseline = pixels(&mut backend, index);
        backend
            .render(name, &[], &cursor, DisplayMode::DebugDamage)
            .expect("first overlay");
        assert_ne!(pixels(&mut backend, index), baseline, "{name}");
        backend
            .render(name, &[], &cursor, DisplayMode::DebugDamage)
            .expect("clean scene");
        assert_eq!(
            pixels(&mut backend, index),
            baseline,
            "{name}: overlay fed back into damage"
        );

        let origin = backend.outputs[index].output.current_location();
        let changed = SceneElement::Solid(SceneSolid {
            buffer: SolidColorBuffer::new((12, 8), [0.7, 0.7, 0.7, 1.0]),
            location: origin + Point::from((17, 11)),
            output_name: name.clone(),
        });
        let scene = [changed];
        backend
            .render(name, &scene, &cursor, DisplayMode::DebugDamage)
            .expect("partial overlay");
        let tinted = pixels(&mut backend, index);
        backend
            .render(name, &scene, &cursor, DisplayMode::DebugDamage)
            .expect("partial cleanup");
        let clean = pixels(&mut backend, index);
        assert_eq!(
            tinted
                .as_chunks::<4>()
                .0
                .iter()
                .zip(clean.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count(),
            12 * 8,
            "{name}: the tint must match the changed rectangle",
        );
        backend
            .render(name, &[], &cursor, DisplayMode::Secure)
            .expect("secure frame");
        assert_eq!(
            pixels(&mut backend, index),
            baseline,
            "{name}: secure frame contained tint"
        );
    }
    eprintln!("damage overlay raster lab ran on SDR and HDR framebuffers");
}
