use smithay::{
    backend::renderer::{Color32F, element::Id, utils::CommitCounter},
    utils::Rectangle,
};

use crate::{
    layout::LayoutRect,
    shell::{
        appearance::{border::BorderFill, shadow},
        hit_test::{SceneBlur, SceneBorder, SceneDamage, SceneFillKind},
    },
};

pub(in crate::shell) struct ViewVisual {
    strips: [BorderStrip; 4],
    shadow: ShadowFill,
    dim: DimFill,
    block_out: BlockOutFill,
    rounding_radius: sweets_config::CornerRadius,
    rounding_id: Id,
    rounding_commit: CommitCounter,
    blur: BlurVisual,
}

struct BlurVisual {
    id: Id,
    commit: CommitCounter,
    parameters: Option<ViewBlurParameters>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct ViewBlurParameters {
    pub(in crate::shell) radius: sweets_config::CornerRadius,
    pub(in crate::shell) mode: sweets_config::BlurMode,
    pub(in crate::shell) strength: sweets_config::BlurStrength,
    pub(in crate::shell) finish: sweets_config::BlurFinish,
    pub(in crate::shell) alpha: sweets_config::ViewOpacity,
}

struct BorderStrip {
    id: Id,
    commit: CommitCounter,
    fill: BorderFill,
    width: i32,
    radius: sweets_config::CornerRadius,
}

/// the falloff cast behind this view, and what it was last drawn with
struct ShadowFill {
    id: Id,
    commit: CommitCounter,
    parameters: Option<ShadowFillParameters>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ShadowFillParameters {
    radius: sweets_config::CornerRadius,
    hole_radius: sweets_config::CornerRadius,
    reach: i32,
    power: u8,
    fill: BorderFill,
}

/// the opaque rectangle this view is replaced by in a blocked capture
struct BlockOutFill {
    id: Id,
    commit: CommitCounter,
}

/// the overlay one view is darkened under while another view holds focus
struct DimFill {
    id: Id,
    commit: CommitCounter,
    parameters: Option<(super::opacity::DrawnDim, sweets_config::CornerRadius)>,
}

impl ViewVisual {
    pub(in crate::shell) fn new() -> Self {
        Self {
            strips: std::array::from_fn(|_| BorderStrip {
                id: Id::new(),
                commit: CommitCounter::default(),
                fill: BorderFill::solid(Color32F::BLACK),
                width: 0,
                radius: sweets_config::CornerRadius::default(),
            }),
            shadow: ShadowFill {
                id: Id::new(),
                commit: CommitCounter::default(),
                parameters: None,
            },
            dim: DimFill {
                id: Id::new(),
                commit: CommitCounter::default(),
                parameters: None,
            },
            block_out: BlockOutFill {
                id: Id::new(),
                commit: CommitCounter::default(),
            },
            rounding_radius: sweets_config::CornerRadius::default(),
            rounding_id: Id::new(),
            rounding_commit: CommitCounter::default(),
            blur: BlurVisual {
                id: Id::new(),
                commit: CommitCounter::default(),
                parameters: None,
            },
        }
    }

    pub(in crate::shell) fn elements(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        fill: BorderFill,
        output_name: &str,
        radius: sweets_config::CornerRadius,
    ) -> Vec<SceneBorder> {
        let width = content.location.0.saturating_sub(outer.location.0);
        if width <= 0 {
            return Vec::new();
        }
        self.strips
            .iter_mut()
            .zip(strip_geometries(outer, content))
            .enumerate()
            .map(|(index, (strip, geometry))| {
                let reshaped = strip.width != width || strip.radius != radius;
                if reshaped {
                    // a ring never damages its middle, so only a new element clears the old shape
                    strip.id = Id::new();
                }
                if reshaped || strip.fill != fill {
                    strip.fill = fill;
                    strip.width = width;
                    strip.radius = radius;
                    strip.commit.increment();
                }
                SceneBorder {
                    clip: None,
                    id: strip.id.clone(),
                    commit: strip.commit,
                    kind: SceneFillKind::Ring,
                    fill: strip.fill,
                    geometry: Rectangle::new(geometry.location.into(), geometry.size.into()),
                    shape: Rectangle::new(outer.location.into(), outer.size.into()),
                    content: Rectangle::new(content.location.into(), content.size.into()),
                    content_radius: radius,
                    outer_radius: None,
                    width,
                    primary: index == 0,
                    output_name: output_name.to_owned(),
                    exclusive_output: false,
                    snapshot_owner: None,
                    special: false,
                }
            })
            .collect()
    }

    /// the falloff drawn behind one view, absent when no policy casts one
    pub(in crate::shell) fn shadow_element(
        &mut self,
        geometry: Option<shadow::ShadowGeometry>,
        power: u8,
        fill: BorderFill,
        output_name: &str,
        special: bool,
    ) -> Option<SceneBorder> {
        let Some(geometry) = geometry else {
            self.disable_shadow();
            return None;
        };
        let parameters = ShadowFillParameters {
            radius: geometry.radius,
            hole_radius: geometry.hole_radius,
            reach: geometry.reach,
            power,
            fill,
        };
        if self.shadow.parameters != Some(parameters) {
            // like a reshaped ring, a reshaped shadow needs a new element
            if self
                .shadow
                .parameters
                .is_some_and(|last| ShadowFillParameters { fill, ..last } != parameters)
            {
                self.shadow.id = Id::new();
            }
            self.shadow.parameters = Some(parameters);
            self.shadow.commit.increment();
        }
        Some(shadow_fill(
            self.shadow.id.clone(),
            self.shadow.commit,
            geometry,
            power,
            fill,
            output_name,
            special,
        ))
    }

    /// forgets the observed shadow so a policy that starts casting one again
    /// is adopted whole rather than blended from a stale paint
    pub(in crate::shell) fn disable_shadow(&mut self) {
        if self.shadow.parameters.take().is_some() {
            self.shadow.commit.increment();
        }
    }

    /// the dim drawn over one view's content, absent when it resolves nothing
    pub(in crate::shell) fn dim_element(
        &mut self,
        content: LayoutRect,
        dim: super::opacity::DrawnDim,
        output_name: &str,
        radius: sweets_config::CornerRadius,
        special: bool,
    ) -> Option<SceneBorder> {
        let parameters = (dim, radius);
        if self.dim.parameters != Some(parameters) {
            self.dim.parameters = Some(parameters);
            self.dim.commit.increment();
        }
        if dim.is_none() {
            return None;
        }
        let rectangle = Rectangle::new(content.location.into(), content.size.into());
        Some(SceneBorder {
            clip: None,
            id: self.dim.id.clone(),
            commit: self.dim.commit,
            kind: SceneFillKind::Whole,
            fill: BorderFill::solid(Color32F::from(dim.channels())),
            geometry: rectangle,
            shape: rectangle,
            content: rectangle,
            content_radius: radius,
            outer_radius: None,
            width: 0,
            primary: true,
            output_name: output_name.to_owned(),
            exclusive_output: false,
            snapshot_owner: None,
            special,
        })
    }

    /// the opaque rectangle that replaces this view in a blocked capture.
    pub(in crate::shell) fn block_out_element(
        &self,
        outer: LayoutRect,
        output_name: &str,
        exclusive_output: bool,
        special: bool,
    ) -> SceneBorder {
        let rectangle = Rectangle::new(outer.location.into(), outer.size.into());
        block_out_fill(
            self.block_out.id.clone(),
            self.block_out.commit,
            rectangle,
            output_name,
            exclusive_output,
            special,
        )
    }

    pub(in crate::shell) fn rounding_damage(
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
            exclusive_output: false,
            special,
        })
    }

    pub(in crate::shell) fn blur_element(
        &mut self,
        geometry: LayoutRect,
        parameters: ViewBlurParameters,
        output_name: &str,
        special: bool,
    ) -> SceneBlur {
        if self.blur.parameters != Some(parameters) {
            self.blur.parameters = Some(parameters);
            self.blur.commit.increment();
        }
        SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: self.blur.id.clone(),
            commit: self.blur.commit,
            geometry: Rectangle::new(geometry.location.into(), geometry.size.into()),
            radius: parameters.radius,
            regions: None,
            clip: None,
            mode: parameters.mode,
            strength: parameters.strength,
            finish: parameters.finish,
            alpha: parameters.alpha.value(),
            alpha_mask: None,
            output_name: output_name.to_owned(),
            exclusive_output: false,
            special,
        }
    }

    pub(in crate::shell) fn disable_blur(&mut self) {
        if self.blur.parameters.take().is_some() {
            self.blur.commit.increment();
        }
    }
}

/// the four strips filling `outer` minus `content`, in top, bottom, left, right order.
pub(in crate::shell) fn strip_geometries(
    outer: LayoutRect,
    content: LayoutRect,
) -> [LayoutRect; 4] {
    let outer_right = outer.location.0.saturating_add(outer.size.0);
    let outer_bottom = outer.location.1.saturating_add(outer.size.1);
    let content_right = content.location.0.saturating_add(content.size.0);
    let content_bottom = content.location.1.saturating_add(content.size.1);
    let span = |from: i32, to: i32| to.saturating_sub(from).max(0);
    [
        LayoutRect::new(
            outer.location,
            (outer.size.0, span(outer.location.1, content.location.1)),
        ),
        LayoutRect::new(
            (outer.location.0, content_bottom),
            (outer.size.0, span(content_bottom, outer_bottom)),
        ),
        LayoutRect::new(
            (outer.location.0, content.location.1),
            (span(outer.location.0, content.location.0), content.size.1),
        ),
        LayoutRect::new(
            (content_right, content.location.1),
            (span(content_right, outer_right), content.size.1),
        ),
    ]
}

/// one shadow rectangle, shared by the live element and the degraded fallback
/// so that the shape has a single definition
pub(in crate::shell) fn shadow_fill(
    id: Id,
    commit: CommitCounter,
    geometry: shadow::ShadowGeometry,
    power: u8,
    fill: BorderFill,
    output_name: &str,
    special: bool,
) -> SceneBorder {
    let support = geometry.support();
    SceneBorder {
        clip: None,
        id,
        commit,
        kind: SceneFillKind::Shadow {
            reach: geometry.reach,
            power,
            radius: geometry.radius,
        },
        fill,
        geometry: Rectangle::new(support.location.into(), support.size.into()),
        shape: Rectangle::new(geometry.shape.location.into(), geometry.shape.size.into()),
        content: Rectangle::new(geometry.hole.location.into(), geometry.hole.size.into()),
        content_radius: geometry.hole_radius,
        outer_radius: None,
        width: 0,
        primary: true,
        output_name: output_name.to_owned(),
        exclusive_output: false,
        snapshot_owner: None,
        special,
    }
}

/// one opaque redaction rectangle, shared by every owner a block-out rule can
/// name so that the shape and colour have a single definition
pub(in crate::shell) fn block_out_fill(
    id: Id,
    commit: CommitCounter,
    rectangle: Rectangle<i32, smithay::utils::Logical>,
    output_name: &str,
    exclusive_output: bool,
    special: bool,
) -> SceneBorder {
    SceneBorder {
        clip: None,
        id,
        commit,
        kind: SceneFillKind::Whole,
        fill: BorderFill::solid(Color32F::BLACK),
        geometry: rectangle,
        shape: rectangle,
        content: rectangle,
        content_radius: sweets_config::CornerRadius::default(),
        outer_radius: None,
        width: 0,
        primary: true,
        output_name: output_name.to_owned(),
        exclusive_output,
        snapshot_owner: None,
        special,
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::Color32F;

    use super::{BorderFill, ViewBlurParameters, ViewVisual};
    use crate::layout::LayoutRect;

    #[test]
    fn strips_tile_the_ring_when_the_two_insets_round_apart() {
        // what a whole-object scale about the outer centre produces: all four
        // edges rounded independently, so the horizontal inset is 5 and the
        // vertical one is 6. Deriving both from one width left the top row
        // above the content and the row below the bottom strip unpainted.
        let outer = LayoutRect::new((201, 224), (880, 992));
        let content = LayoutRect::new((206, 230), (870, 980));
        let strips = super::strip_geometries(outer, content);

        let covered = |x: i32, y: i32| {
            strips.iter().any(|strip| {
                x >= strip.location.0
                    && y >= strip.location.1
                    && x < strip.location.0 + strip.size.0
                    && y < strip.location.1 + strip.size.1
            })
        };
        let inside_content = |x: i32, y: i32| {
            x >= content.location.0
                && y >= content.location.1
                && x < content.location.0 + content.size.0
                && y < content.location.1 + content.size.1
        };
        for y in outer.location.1..outer.location.1 + outer.size.1 {
            for x in outer.location.0..outer.location.0 + outer.size.0 {
                assert_eq!(
                    covered(x, y),
                    !inside_content(x, y),
                    "({x}, {y}) is painted by neither the ring nor the content, \
                     or by both"
                );
            }
        }
    }

    #[test]
    fn rounded_border_has_one_primary_ring_owner() {
        let mut visual = ViewVisual::new();
        let outer = LayoutRect::new((10, 20), (308, 208));
        let content = LayoutRect::new((14, 24), (300, 200));
        let elements = visual.elements(
            outer,
            content,
            BorderFill::solid(Color32F::BLACK),
            "test",
            sweets_config::CornerRadius::uniform(64),
        );

        assert_eq!(elements.len(), 4);
        assert_eq!(elements.iter().filter(|border| border.primary).count(), 1);
        assert_eq!(
            elements
                .iter()
                .find(|border| border.primary)
                .map(|border| border.shape),
            Some(smithay::utils::Rectangle::new(
                outer.location.into(),
                outer.size.into()
            ))
        );

        let first_commit = elements
            .iter()
            .find(|border| border.primary)
            .map(|border| border.commit)
            .expect("rounded border has a primary element");
        let changed = visual.elements(
            outer,
            content,
            BorderFill::solid(Color32F::BLACK),
            "test",
            sweets_config::CornerRadius::uniform(96),
        );
        assert_ne!(
            changed
                .iter()
                .find(|border| border.primary)
                .map(|border| border.commit),
            Some(first_commit)
        );
    }

    #[test]
    fn a_reshaped_ring_or_shadow_is_a_new_element_and_a_repainted_one_is_not() {
        let mut visual = ViewVisual::new();
        let outer = LayoutRect::new((10, 20), (308, 208));
        let content = LayoutRect::new((14, 24), (300, 200));
        let wide = LayoutRect::new((19, 29), (290, 190));
        let black = BorderFill::solid(Color32F::BLACK);
        let white = BorderFill::solid(Color32F::from([1.0; 4]));
        let small = sweets_config::CornerRadius::uniform(12);
        let large = sweets_config::CornerRadius::uniform(24);

        let mut ring = |content, fill, radius| {
            visual.elements(outer, content, fill, "test", radius)[0]
                .id
                .clone()
        };
        let first = ring(content, black, small);
        assert_eq!(ring(content, white, small), first);
        let widened = ring(wide, white, small);
        assert_ne!(widened, first);
        assert_ne!(ring(wide, white, large), widened);

        let mut shadow = |fill, radius| {
            let config = sweets_config::ShadowConfig::default();
            let geometry = super::shadow::geometry(outer, content, radius, config);
            visual
                .shadow_element(Some(geometry), 2, fill, "test", false)
                .map(|shadow| shadow.id)
        };
        let first = shadow(black, small);
        assert_eq!(shadow(white, small), first);
        assert_ne!(shadow(white, large), first);
    }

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

    #[test]
    fn blur_identity_is_stable_and_visual_transitions_advance_commit() {
        let mut visual = ViewVisual::new();
        let geometry = LayoutRect::new((10, 20), (300, 200));
        let radius = sweets_config::CornerRadius::uniform(12);
        let strength = sweets_config::BlurStrength::new(8).expect("valid strength");
        let scene = ViewBlurParameters {
            radius,
            mode: sweets_config::BlurMode::Scene,
            strength,
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: sweets_config::ViewOpacity::OPAQUE,
        };

        let first = visual.blur_element(geometry, scene, "test", false);
        let stable =
            visual.blur_element(LayoutRect::new((30, 40), (300, 200)), scene, "test", false);
        assert_eq!(stable.id, first.id);
        assert_eq!(stable.commit, first.commit);

        let optimized = visual.blur_element(
            geometry,
            ViewBlurParameters {
                mode: sweets_config::BlurMode::Optimized,
                ..scene
            },
            "test",
            false,
        );
        assert_ne!(optimized.commit, stable.commit);

        visual.disable_blur();
        let restored = visual.blur_element(geometry, scene, "test", false);
        assert_eq!(restored.id, first.id);
        assert_ne!(restored.commit, first.commit);
    }
}
