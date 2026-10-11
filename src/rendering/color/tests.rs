use super::{HdrComposition, HdrCursorElement, HdrEncodeElement, HdrOutputSpace};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ExportMem, ImportMem, Offscreen, Renderer, TextureMapping,
            damage::OutputDamageTracker,
            element::{
                Element, Id, Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::SolidColorRenderElement,
                texture::TextureRenderElement,
            },
            gles::{GlesRenderer, GlesTexture},
            utils::CommitCounter,
        },
    },
    render_elements,
    utils::{Physical, Rectangle, Transform},
};

render_elements! {
    Marker<=GlesRenderer>;
    Solid=SolidColorRenderElement,
    Texture=TextureRenderElement<GlesTexture>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Cursor=HdrCursorElement,
    Encode=HdrEncodeElement,
}

fn solid(id: Id, geometry: Rectangle<i32, Physical>, color: [f32; 4]) -> SolidColorRenderElement {
    SolidColorRenderElement::new(
        id,
        geometry,
        CommitCounter::default(),
        color,
        Kind::Unspecified,
    )
}

fn reference(rgb: [f32; 3], white: u16) -> [u32; 3] {
    let matrix = crate::color::Primaries::BT709
        .conversion(crate::color::Primaries::BT2020)
        .expect("matrix");
    let linear =
        glam::DVec3::from_array(rgb.map(|x| f64::from(x).signum() * f64::from(x).abs().powf(2.2)));
    (matrix * linear * f64::from(white))
        .to_array()
        .map(|nits| (crate::color::pq::encode(nits) * 1023.0).round() as u32)
}

fn draw(
    renderer: &mut GlesRenderer,
    target: &mut GlesTexture,
    tracker: &mut OutputDamageTracker,
    frame: &super::output::HdrFrame,
) -> Vec<Rectangle<i32, Physical>> {
    let mut fb = renderer.bind(target).expect("target bind");
    let result = tracker
        .render_output(
            renderer,
            &mut fb,
            1,
            std::slice::from_ref(&frame.element),
            [0.0, 0.0, 0.0, 1.0],
        )
        .expect("encoding");
    result.sync.wait().expect("encode fence");
    result.damage.cloned().unwrap_or_default()
}

fn pixels(
    renderer: &mut GlesRenderer,
    target: &mut GlesTexture,
    size: (i32, i32),
) -> Vec<[u32; 3]> {
    let fb = renderer.bind(target).expect("read bind");
    let mapping = renderer
        .copy_framebuffer(&fb, Rectangle::from_size(size.into()), Fourcc::Abgr2101010)
        .expect("packed copy");
    assert_eq!(mapping.format(), Fourcc::Abgr2101010);
    let bytes = renderer.map_texture(&mapping).expect("packed map");
    bytes
        .chunks_exact(size.0 as usize * 4)
        .flat_map(|row| {
            row.chunks_exact(4).map(|bytes| {
                let pixel = u32::from_ne_bytes(bytes.try_into().expect("pixel"));
                [pixel & 1023, (pixel >> 10) & 1023, (pixel >> 20) & 1023]
            })
        })
        .collect()
}

fn close(actual: [u32; 3], expected: [u32; 3]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "{actual:?} vs {expected:?}"
    );
}

#[test]
fn hdr_encoder_preserves_extended_fp16_and_matches_pq() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
        eprintln!("EGL surfaceless unavailable; HDR raster lab skipped");
        return;
    };
    let space = HdrOutputSpace {
        mode_size: (64, 32).into(),
        scale: 1.0,
        transform: Transform::Normal,
    };
    let mut hdr = HdrComposition::new(&mut renderer, space).expect("HDR initialization");
    let mut target: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr2101010, (64, 32).into())
        .expect("10-bit target");
    let mut damage = OutputDamageTracker::new(space.mode_size, 1.0, space.transform);
    for rgb in [
        [0.0_f32; 3],
        [0.5; 3],
        [1.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [4.0; 3],
        [1.0, -0.25, 0.5],
    ] {
        let frame = hdr
            .render::<SolidColorRenderElement>(
                &mut renderer,
                space,
                &[],
                [rgb[0], rgb[1], rgb[2], 1.0],
                203,
                "test",
            )
            .expect("scene");
        draw(&mut renderer, &mut target, &mut damage, &frame);
        for actual in pixels(&mut renderer, &mut target, (64, 32)) {
            close(actual, reference(rgb, 203));
        }
    }
    let foreground = solid(
        Id::new(),
        Rectangle::from_size(space.mode_size),
        [2.0, -0.5, 0.25, 0.5],
    );
    let frame = hdr
        .render(
            &mut renderer,
            space,
            &[foreground],
            [0.4, 0.4, 0.4, 1.0],
            203,
            "test",
        )
        .expect("FP16 blend");
    draw(&mut renderer, &mut target, &mut damage, &frame);
    close(
        pixels(&mut renderer, &mut target, (64, 32))[0],
        reference([2.2, -0.3, 0.45], 203),
    );
    eprintln!("HDR raster lab executed: eight signed/extended PQ vectors and FP16 blending");
}

#[test]
fn hdr_damage_is_retained_and_brightness_invalidates_once() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
        eprintln!("EGL surfaceless unavailable; HDR damage lab skipped");
        return;
    };
    let space = HdrOutputSpace {
        mode_size: (64, 32).into(),
        scale: 1.0,
        transform: Transform::Normal,
    };
    let mut hdr = HdrComposition::new(&mut renderer, space).expect("HDR initialization");
    let mut target: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr2101010, (64, 32).into())
        .expect("target");
    let mut tracker = OutputDamageTracker::new(space.mode_size, space.scale, space.transform);
    let id = Id::new();
    let area =
        |rects: &[Rectangle<i32, Physical>]| rects.iter().map(|r| r.size.w * r.size.h).sum::<i32>();
    let mut previous_id = None;
    let mut previous_commit = None;
    for (position, white, expected) in [
        (0, 203, 2048),
        (0, 203, 0),
        (10, 203, 32),
        (10, 100, 2048),
        (10, 100, 0),
    ] {
        let cursor = solid(
            id.clone(),
            Rectangle::new((position, 0).into(), (4, 4).into()),
            [1.0; 4],
        );
        let frame = hdr
            .render(
                &mut renderer,
                space,
                &[cursor],
                [0.0, 0.0, 0.0, 1.0],
                white,
                "test",
            )
            .expect("scene");
        assert!(frame.states.element_was_presented(id.clone()));
        if let Some(previous) = &previous_id {
            assert_eq!(frame.element.id(), previous);
        }
        let encode_damage = frame
            .element
            .damage_since(space.scale.into(), previous_commit);
        assert_eq!(area(&encode_damage), expected, "intermediate damage");
        if expected == 0 {
            assert_eq!(Some(frame.element.current_commit()), previous_commit);
        }
        assert_eq!(
            area(&draw(&mut renderer, &mut target, &mut tracker, &frame)),
            expected,
            "downstream age-1 damage"
        );
        previous_id = Some(frame.element.id().clone());
        previous_commit = Some(frame.element.current_commit());
        let white = reference([1.0; 3], white);
        for (index, pixel) in pixels(&mut renderer, &mut target, (64, 32))
            .into_iter()
            .enumerate()
        {
            let x = (index % 64) as i32;
            let y = (index / 64) as i32;
            close(
                pixel,
                if x >= position && x < position + 4 && y < 4 {
                    white
                } else {
                    [0; 3]
                },
            );
        }
    }
    eprintln!(
        "HDR damage lab executed: stable identity, age-1 local damage, brightness-only encoding and idle"
    );
}

#[test]
fn hdr_geometry_applies_scale_and_output_transform_once() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
        eprintln!("EGL surfaceless unavailable; HDR geometry lab skipped");
        return;
    };
    let mut space = HdrOutputSpace {
        mode_size: (64, 32).into(),
        scale: 1.0,
        transform: Transform::Normal,
    };
    let mut hdr = HdrComposition::new(&mut renderer, space).expect("HDR initialization");
    let white = renderer
        .import_memory(&[255; 64], Fourcc::Abgr8888, (4, 4).into(), false)
        .expect("white marker");
    let logical_id = Id::new();
    let mut target: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr2101010, (64, 32).into())
        .expect("target");
    for (scale, transform) in [
        (1.0, Transform::Normal),
        (1.5, Transform::Normal),
        (1.5, Transform::_90),
        (1.5, Transform::Flipped90),
    ] {
        space.scale = scale;
        space.transform = transform;
        let size = space.scene_size();
        let rectangles = [
            Rectangle::new((0, 0).into(), (5, 3).into()),
            Rectangle::new((size.w - 7, 0).into(), (7, 5).into()),
            Rectangle::new((0, size.h - 7).into(), (3, 7).into()),
            Rectangle::new((size.w - 5, size.h - 3).into(), (5, 3).into()),
        ];
        let colors = [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 0.0, 1.0],
        ];
        let mut scene = rectangles
            .into_iter()
            .zip(colors)
            .map(|(rect, color)| Marker::from(solid(Id::new(), rect, color)))
            .collect::<Vec<_>>();
        // a 4x4 logical marker with a stable Id; only its geometry follows the scale
        scene.push(Marker::from(TextureRenderElement::from_static_texture(
            logical_id.clone(),
            renderer.context_id(),
            (20.0, 10.0),
            white.clone(),
            1,
            Transform::Normal,
            None,
            None,
            None,
            None,
            Kind::Unspecified,
        )));
        let marker_side = (4.0 * scale) as i32;
        let rectangles = rectangles.into_iter().chain([Rectangle::new(
            (20, 10).into(),
            (marker_side, marker_side).into(),
        )]);
        let colors = colors.into_iter().chain([[1.0; 4]]).collect::<Vec<_>>();
        let frame = hdr
            .render(
                &mut renderer,
                space,
                &scene,
                [0.0, 0.0, 0.0, 1.0],
                203,
                "test",
            )
            .expect("transformed scene");
        assert_eq!(
            frame.element.geometry(scale.into()),
            Rectangle::from_size(size)
        );
        let mut tracker = OutputDamageTracker::new(space.mode_size, scale, transform);
        draw(&mut renderer, &mut target, &mut tracker, &frame);
        let actual = pixels(&mut renderer, &mut target, (64, 32));
        let transformed = rectangles
            .map(|rect| transform.invert().transform_rect_in(rect, &size))
            .collect::<Vec<_>>();
        for y in 0..32 {
            for x in 0..64 {
                let expected = transformed
                    .iter()
                    .zip(&colors)
                    .find(|(rect, _)| rect.contains((x, y)))
                    .map(|(_, color)| reference([color[0], color[1], color[2]], 203))
                    .unwrap_or([0; 3]);
                close(actual[(y * 64 + x) as usize], expected);
            }
        }
    }
    eprintln!(
        "HDR geometry lab executed: fractional scale, in-place changes with a logical marker, 90-degree and flipped corners"
    );
    let mut other = crate::rendering::surfaceless_renderer().expect("replacement context");
    let frame = hdr
        .render::<SolidColorRenderElement>(&mut other, space, &[], [1.0; 4], 203, "test")
        .expect("context replacement");
    let mut replacement: GlesTexture = other
        .create_buffer(Fourcc::Abgr2101010, (64, 32).into())
        .expect("replacement target");
    let mut tracker = OutputDamageTracker::new(space.mode_size, space.scale, space.transform);
    draw(&mut other, &mut replacement, &mut tracker, &frame);
    for pixel in pixels(&mut other, &mut replacement, (64, 32)) {
        close(pixel, reference([1.0; 3], 203));
    }
}

#[test]
fn encoded_cursor_leaves_the_scene_and_is_drawn_once() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
        eprintln!("EGL surfaceless unavailable; HDR cursor lab skipped");
        return;
    };
    let space = HdrOutputSpace {
        mode_size: (64, 32).into(),
        scale: 1.0,
        transform: Transform::Normal,
    };
    let mut hdr = HdrComposition::new(&mut renderer, space).expect("HDR initialization");
    let mut target: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr2101010, (64, 32).into())
        .expect("target");
    let mut tracker = OutputDamageTracker::new(space.mode_size, 1.0, space.transform);
    // opaque white, then black at half alpha, which darkens twice if drawn twice
    let mut bytes = [0_u8; 32];
    bytes[..8].copy_from_slice(&[255, 255, 255, 255, 0, 0, 0, 128]);
    let image = MemoryRenderBuffer::from_slice(
        &bytes,
        Fourcc::Argb8888,
        (4, 2),
        1,
        Transform::Normal,
        None,
    );
    let grey = reference([0.5; 3], 203);
    let shaded = grey.map(|code| (f64::from(code) * 127.0 / 255.0).round() as u32);
    let mut scene_commit = None;
    let mut cursor_id = None;
    for x in [8, 20] {
        let cursor = MemoryRenderBufferRenderElement::from_buffer(
            &mut renderer,
            (f64::from(x), 4.0),
            &image,
            None,
            None,
            None,
            Kind::Cursor,
        )
        .expect("cursor");
        let frame = hdr
            .render(
                &mut renderer,
                space,
                &[Marker::from(cursor)],
                [0.5, 0.5, 0.5, 1.0],
                203,
                "test",
            )
            .expect("scene");
        assert_eq!(frame.cursors.len(), 1, "the cursor leaves the scene");
        let id = frame.cursors[0].id().clone();
        assert!(
            cursor_id
                .replace(id.clone())
                .is_none_or(|previous| previous == id)
        );
        if let Some(commit) = scene_commit {
            assert_eq!(
                frame.element.current_commit(),
                commit,
                "cursor motion repaints the scene"
            );
        }
        scene_commit = Some(frame.element.current_commit());
        let scanout = frame
            .cursors
            .into_iter()
            .map(Marker::from)
            .chain([Marker::from(frame.element)])
            .collect::<Vec<_>>();
        let mut fb = renderer.bind(&mut target).expect("target bind");
        let result = tracker
            .render_output(&mut renderer, &mut fb, 0, &scanout, [0.0, 0.0, 0.0, 1.0])
            .expect("final pass");
        result.sync.wait().expect("final fence");
        drop(fb);
        let actual = pixels(&mut renderer, &mut target, (64, 32));
        for (index, pixel) in actual.into_iter().enumerate() {
            let point = ((index % 64) as i32, (index / 64) as i32);
            let expected = match point {
                (column, 4) if column == x => reference([1.0; 3], 203),
                (column, 4) if column == x + 1 => shaded,
                _ => grey,
            };
            close(pixel, expected);
        }
    }
    // the plane is copied again only for a new identity, so a new reference white needs one
    let cursor = MemoryRenderBufferRenderElement::from_buffer(
        &mut renderer,
        (20.0, 4.0),
        &image,
        None,
        None,
        None,
        Kind::Cursor,
    )
    .expect("cursor");
    let frame = hdr
        .render(
            &mut renderer,
            space,
            &[Marker::from(cursor)],
            [0.5, 0.5, 0.5, 1.0],
            100,
            "test",
        )
        .expect("dimmer scene");
    assert_ne!(Some(frame.cursors[0].id()), cursor_id.as_ref());
    // a scaled image cannot use the plane, so it stays in the scene
    let scaled = MemoryRenderBuffer::from_slice(
        &bytes,
        Fourcc::Argb8888,
        (4, 2),
        2,
        Transform::Normal,
        None,
    );
    let cursor = MemoryRenderBufferRenderElement::from_buffer(
        &mut renderer,
        (8.0, 4.0),
        &scaled,
        None,
        None,
        None,
        Kind::Cursor,
    )
    .expect("scaled cursor");
    let id = cursor.id().clone();
    let frame = hdr
        .render(
            &mut renderer,
            space,
            &[Marker::from(cursor)],
            [0.5, 0.5, 0.5, 1.0],
            203,
            "test",
        )
        .expect("scaled scene");
    assert!(frame.cursors.is_empty());
    assert!(frame.states.element_was_presented(id));
    eprintln!(
        "HDR cursor lab executed: encoded apart, drawn once at SDR white, motion leaves the scene idle"
    );
}
