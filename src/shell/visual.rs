use smithay::backend::renderer::{Color32F, element::solid::SolidColorBuffer};

use crate::{layout::LayoutRect, shell::hit_test::SceneBorder};

pub(super) struct ViewVisual {
    strips: [SolidColorBuffer; 4],
}

impl ViewVisual {
    pub(super) fn new() -> Self {
        Self {
            strips: std::array::from_fn(|_| SolidColorBuffer::new((0, 0), Color32F::BLACK)),
        }
    }

    pub(super) fn elements(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        color: Color32F,
        output_name: &str,
    ) -> Vec<SceneBorder> {
        let width = content.location.0.saturating_sub(outer.location.0);
        if width <= 0 {
            return Vec::new();
        }
        self.strips
            .iter_mut()
            .zip(strip_geometries(outer, content, width))
            .map(|(buffer, geometry)| {
                buffer.update(geometry.size, color);
                SceneBorder {
                    buffer: buffer.clone(),
                    location: geometry.location.into(),
                    output_name: output_name.to_owned(),
                }
            })
            .collect()
    }
}

fn strip_geometries(outer: LayoutRect, content: LayoutRect, width: i32) -> [LayoutRect; 4] {
    [
        LayoutRect::new(outer.location, (outer.size.0, width)),
        LayoutRect::new(
            (
                outer.location.0,
                content.location.1.saturating_add(content.size.1),
            ),
            (outer.size.0, width),
        ),
        LayoutRect::new(
            (outer.location.0, content.location.1),
            (width, content.size.1),
        ),
        LayoutRect::new(
            (
                content.location.0.saturating_add(content.size.0),
                content.location.1,
            ),
            (width, content.size.1),
        ),
    ]
}
