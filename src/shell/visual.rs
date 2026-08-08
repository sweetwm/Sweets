use smithay::{
    backend::renderer::{Color32F, element::Id, utils::CommitCounter},
    utils::Rectangle,
};

use crate::{
    layout::LayoutRect,
    shell::hit_test::{SceneBorder, SceneDamage},
};

pub(super) struct ViewVisual {
    strips: [BorderStrip; 4],
    rounding_radius: sweets_config::CornerRadius,
    rounding_id: Id,
    rounding_commit: CommitCounter,
}

struct BorderStrip {
    id: Id,
    commit: CommitCounter,
    color: Color32F,
}

impl ViewVisual {
    pub(super) fn new() -> Self {
        Self {
            strips: std::array::from_fn(|_| BorderStrip {
                id: Id::new(),
                commit: CommitCounter::default(),
                color: Color32F::BLACK,
            }),
            rounding_radius: sweets_config::CornerRadius::default(),
            rounding_id: Id::new(),
            rounding_commit: CommitCounter::default(),
        }
    }

    pub(super) fn elements(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        color: Color32F,
        output_name: &str,
        radius: sweets_config::CornerRadius,
    ) -> Vec<SceneBorder> {
        let width = content.location.0.saturating_sub(outer.location.0);
        if width <= 0 {
            return Vec::new();
        }
        self.strips
            .iter_mut()
            .zip(strip_geometries(outer, content, width))
            .map(|(strip, geometry)| {
                if strip.color != color {
                    strip.color = color;
                    strip.commit.increment();
                }
                SceneBorder {
                    id: strip.id.clone(),
                    commit: strip.commit,
                    color: strip.color,
                    geometry: Rectangle::new(geometry.location.into(), geometry.size.into()),
                    shape: Rectangle::new(outer.location.into(), outer.size.into()),
                    content_radius: radius,
                    width,
                    output_name: output_name.to_owned(),
                    snapshot_owner: None,
                    special: false,
                }
            })
            .collect()
    }

    pub(super) fn rounding_damage(
        &mut self,
        radius: sweets_config::CornerRadius,
        geometry: LayoutRect,
        output_name: &str,
        special: bool,
    ) -> Option<SceneDamage> {
        if self.rounding_radius == radius && radius.is_zero() {
            return None;
        }
        if self.rounding_radius != radius {
            self.rounding_radius = radius;
            self.rounding_commit.increment();
        }
        Some(SceneDamage {
            id: self.rounding_id.clone(),
            commit: self.rounding_commit,
            geometry: Rectangle::new(geometry.location.into(), geometry.size.into()),
            output_name: output_name.to_owned(),
            special,
        })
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

#[cfg(test)]
mod tests {
    use super::ViewVisual;
    use crate::layout::LayoutRect;

    #[test]
    fn rounded_damage_is_stable_and_square_transition_is_one_shot() {
        let mut visual = ViewVisual::new();
        let geometry = LayoutRect::new((10, 20), (300, 200));
        let rounded = sweets_config::CornerRadius::uniform(12);

        let first = visual
            .rounding_damage(rounded, geometry, "test", false)
            .expect("enabling rounding emits complete visual damage");
        let stable = visual
            .rounding_damage(rounded, geometry, "test", false)
            .expect("active rounding retains its damage identity");
        assert_eq!(stable.commit, first.commit);
        assert!(
            visual
                .rounding_damage(Default::default(), geometry, "test", false)
                .is_some()
        );
        assert!(
            visual
                .rounding_damage(Default::default(), geometry, "test", false)
                .is_none()
        );
    }
}
