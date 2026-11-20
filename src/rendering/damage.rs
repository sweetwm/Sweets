use smithay::{
    backend::renderer::{
        Renderer,
        damage::OutputDamageTracker,
        element::{
            Element, Id, Kind, RenderElement, UnderlyingStorage, solid::SolidColorRenderElement,
        },
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    output::Output,
    utils::{Buffer, Physical, Point, Rectangle, Scale, Transform, user_data::UserDataMap},
};

use crate::shell::SurfaceDamagePolicy;

use super::{OutputSceneRenderer, RenderTarget, SceneRenderElement};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DisplayMode {
    Normal,
    DebugDamage,
    Secure,
}

impl DisplayMode {
    pub(crate) fn target(self) -> RenderTarget {
        if self == Self::Secure {
            RenderTarget::SecureDisplay
        } else {
            RenderTarget::Display
        }
    }
}

impl OutputSceneRenderer {
    pub(crate) fn clear_damage_overlay(&mut self) {
        self.debug_damage = None;
    }

    pub(crate) fn add_damage_overlay(
        &mut self,
        output: &Output,
        mode: DisplayMode,
        elements: &mut Vec<SceneRenderElement>,
    ) {
        if mode != DisplayMode::DebugDamage {
            self.clear_damage_overlay();
            return;
        }

        let tracker = self
            .debug_damage
            .get_or_insert_with(|| Box::new(OutputDamageTracker::from_output(output)));
        // sample the clean scene at age one so tint and swapchain history cannot feed back
        let Ok((Some(damage), _)) = tracker.damage_output(1, elements) else {
            return;
        };
        let below_cursor = elements
            .iter()
            .take_while(|element| element.kind() == Kind::Cursor)
            .count();
        elements.splice(
            below_cursor..below_cursor,
            damage.iter().map(|rect| {
                SolidColorRenderElement::new(
                    Id::new(),
                    *rect,
                    CommitCounter::default(),
                    [0.3, 0.0, 0.0, 0.3],
                    Kind::Unspecified,
                )
                .into()
            }),
        );
    }
}

/// expands a changed element's damage to its complete clipped geometry.
pub(super) struct FullCommitDamage<E>(E);

impl<E> FullCommitDamage<E> {
    pub(super) fn new(element: E) -> Self {
        Self(element)
    }
}

impl<E: Element> Element for FullCommitDamage<E> {
    fn id(&self) -> &Id {
        self.0.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.0.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.0.location(scale)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.0.src()
    }

    fn transform(&self) -> Transform {
        self.0.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.0.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.current_commit()) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.geometry(scale).size)])
        }
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.0.opaque_regions(scale)
    }

    fn alpha(&self) -> f32 {
        self.0.alpha()
    }

    fn kind(&self) -> Kind {
        self.0.kind()
    }
}

impl<R, E> RenderElement<R> for FullCommitDamage<E>
where
    R: Renderer,
    E: RenderElement<R>,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        self.0.draw(frame, src, dst, damage, opaque_regions, cache)
    }

    fn underlying_storage(&self, renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        self.0.underlying_storage(renderer)
    }
}

pub(super) fn requires_full_commit_damage(policy: SurfaceDamagePolicy, scale: f64) -> bool {
    policy == SurfaceDamagePolicy::FullOnFractionalScale && scale.fract() != 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_damage_expands_only_on_fractional_outputs() {
        assert!(requires_full_commit_damage(
            SurfaceDamagePolicy::FullOnFractionalScale,
            1.5
        ));
        assert!(!requires_full_commit_damage(
            SurfaceDamagePolicy::FullOnFractionalScale,
            1.0
        ));
        assert!(!requires_full_commit_damage(
            SurfaceDamagePolicy::Tracked,
            1.5
        ));
    }
}
