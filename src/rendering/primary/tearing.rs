use smithay::{
    backend::renderer::element::{Element, Id, Kind},
    desktop::utils::with_surfaces_surface_tree,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Physical, Rectangle, Scale, Size, Transform},
};
use sweets_ipc::{TearingFallback, WindowId};

use super::SceneRenderElement;
use crate::protocol::tearing::committed_async;

pub(crate) struct TearingCandidate {
    pub(crate) window: WindowId,
    pub(crate) root: WlSurface,
    pub(crate) rule: Option<bool>,
}

pub(crate) struct TearingIntent {
    pub(crate) candidate: Option<TearingCandidate>,
    pub(crate) fallback: Option<TearingFallback>,
}

impl TearingIntent {
    pub(crate) fn blocked(reason: TearingFallback) -> Self {
        Self {
            candidate: None,
            fallback: Some(reason),
        }
    }

    pub(crate) fn check_hint(&mut self) {
        let Some(candidate) = &self.candidate else {
            return;
        };
        if self.fallback.is_some() {
            return;
        }
        let fallback = match candidate.rule {
            Some(false) => Some(TearingFallback::WindowRule),
            Some(true) => None,
            None => {
                let mut hint = false;
                with_surfaces_surface_tree(&candidate.root, |_, states| {
                    hint |= committed_async(states);
                });
                (!hint).then_some(TearingFallback::ClientHint)
            }
        };
        self.fallback = fallback;
    }

    /// Check the visible buffer owners in renderer stacking order. An opaque
    /// child can cover its root completely and carry the only relevant hint.
    pub(crate) fn inspect(
        &self,
        elements: &[SceneRenderElement],
        scale: f64,
        size: Size<i32, Physical>,
    ) -> (Option<bool>, Option<TearingFallback>) {
        if let Some(reason) = self.fallback
            && !matches!(
                reason,
                TearingFallback::ClientHint | TearingFallback::WindowRule
            )
        {
            return (None, Some(reason));
        }
        let Some(candidate) = &self.candidate else {
            return (None, Some(TearingFallback::NoFullscreenWindow));
        };

        let mut owners = Vec::new();
        with_surfaces_surface_tree(&candidate.root, |surface, states| {
            owners.push((Id::from_wayland_resource(surface), committed_async(states)));
        });
        let scale = Scale::from(scale);
        let mut uncovered = vec![Rectangle::from_size(size)];
        let mut async_hint = false;
        let mut sync_hint = false;
        for element in elements {
            if element.kind() == Kind::Cursor || matches!(element, SceneRenderElement::Damage(_)) {
                continue;
            }
            let geometry = element.geometry(scale);
            if !uncovered.iter().any(|area| area.overlaps(geometry)) {
                continue;
            }
            if !matches!(
                element,
                SceneRenderElement::Surface(_)
                    | SceneRenderElement::ClippedSurface(_)
                    | SceneRenderElement::FullDamageClippedSurface(_)
            ) || element.alpha() < 1.0
                || element.transform() != Transform::Normal
                || (element.src().size.w - f64::from(geometry.size.w)).abs() > 0.01
                || (element.src().size.h - f64::from(geometry.size.h)).abs() > 0.01
            {
                return (None, Some(TearingFallback::Scene));
            }
            let Some((_, hint)) = owners.iter().find(|(id, _)| id == element.id()) else {
                return (None, Some(TearingFallback::Scene));
            };
            async_hint |= *hint;
            sync_hint |= !hint;
            uncovered = Rectangle::subtract_rects_many(
                uncovered,
                element.opaque_regions(scale).into_iter().map(|mut opaque| {
                    opaque.loc += geometry.loc;
                    opaque
                }),
            );
            if uncovered.is_empty() {
                let hint = (async_hint != sync_hint).then_some(async_hint);
                let fallback = match candidate.rule {
                    Some(false) => Some(TearingFallback::WindowRule),
                    Some(true) => None,
                    None if hint == Some(true) => None,
                    None => Some(TearingFallback::ClientHint),
                };
                return (hint, fallback);
            }
        }
        (None, Some(TearingFallback::Scene))
    }
}
