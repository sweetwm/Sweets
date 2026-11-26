use crate::{
    AnimationCurve, AnimationDuration, LayerAnimationSpec, SlideDistance, SlideOrigin,
    WindowAnimationType, animation::WindowAnimationPatch,
};

/// Map and unmap consume independent layer animation rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayerAnimationFamily {
    Open,
    Close,
}

/// animation fields supplied by matching rules for one layer transition
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayerAnimationOverride {
    pub(super) enabled: Option<bool>,
    pub(super) patch: WindowAnimationPatch,
}

impl LayerAnimationOverride {
    pub const fn enabled(self) -> Option<bool> {
        self.enabled
    }

    pub const fn origin(self) -> Option<SlideOrigin> {
        self.patch.origin
    }

    pub const fn distance(self) -> Option<SlideDistance> {
        self.patch.distance
    }

    pub const fn duration(self) -> Option<AnimationDuration> {
        self.patch.duration
    }

    pub const fn effect(self) -> Option<(WindowAnimationType, bool)> {
        self.patch.effect
    }

    pub const fn curve(self) -> Option<AnimationCurve> {
        self.patch.curve
    }

    /// apply the supplied style fields to the configured family spec
    pub fn apply(self, spec: LayerAnimationSpec) -> LayerAnimationSpec {
        spec.with_patch(self.patch)
    }

    fn overlay(&mut self, later: Self) {
        if later.enabled.is_some() {
            self.enabled = later.enabled;
        }
        self.patch.overlay(later.patch);
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct LayerAnimationPolicy {
    pub(super) open: LayerAnimationOverride,
    pub(super) close: LayerAnimationOverride,
}

impl LayerAnimationPolicy {
    pub(super) fn for_family(self, family: LayerAnimationFamily) -> LayerAnimationOverride {
        match family {
            LayerAnimationFamily::Open => self.open,
            LayerAnimationFamily::Close => self.close,
        }
    }

    pub(super) fn overlay(&mut self, later: Self) {
        self.open.overlay(later.open);
        self.close.overlay(later.close);
    }

    pub(super) fn is_empty(self) -> bool {
        self == Self::default()
    }
}
