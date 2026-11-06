use smithay::{
    backend::drm::compositor::FrameFlags,
    utils::{Logical, Rectangle, Transform},
};
use sweets_config::NativeRenderConfig;

use crate::{rendering::surface_tree_constant_alpha_is_opaque, shell::SceneElement};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PlanePolicy {
    primary: bool,
    cursor: bool,
    inputs: PlanePolicyInputs,
}

impl PlanePolicy {
    pub(super) fn for_output(
        output_name: &str,
        output_geometry: Rectangle<i32, Logical>,
        transform: Transform,
        scene: &[SceneElement],
        fullscreen: bool,
        secure_scene: bool,
        render_config: NativeRenderConfig,
    ) -> Self {
        let mut output_elements = scene
            .iter()
            .filter(|element| element.visible_on_output(output_name, output_geometry));
        let first = output_elements.next();
        let mut single_surface = matches!(first, Some(SceneElement::Surface(_)));
        let mut has_effect = first.is_some_and(SceneElement::has_framebuffer_effect);
        for element in output_elements {
            single_surface = false;
            has_effect |= element.has_framebuffer_effect();
        }
        let compositor_opacity_opaque = first.is_some_and(|element| match element {
            SceneElement::Surface(surface) => surface.opacity >= 1.0,
            _ => true,
        });
        let constant_alpha_opaque = first.is_some_and(|element| match element {
            SceneElement::Surface(surface) => {
                surface_tree_constant_alpha_is_opaque(&surface.surface)
            }
            _ => true,
        });
        Self::from_inputs(PlanePolicyInputs {
            fullscreen,
            single_surface,
            compositor_opacity_opaque,
            constant_alpha_opaque,
            has_effect,
            secure_scene,
            hdr: false,
            disable_cursor_plane: render_config.disable_cursor_plane(),
            disable_direct_scanout: render_config.disable_direct_scanout(),
            normal_transform: transform == Transform::Normal,
        })
    }

    fn from_inputs(inputs: PlanePolicyInputs) -> Self {
        Self {
            primary: inputs.fullscreen
                && inputs.single_surface
                && inputs.compositor_opacity_opaque
                && inputs.constant_alpha_opaque
                && !inputs.has_effect
                && !inputs.secure_scene
                && !inputs.hdr
                && !inputs.disable_direct_scanout
                && inputs.normal_transform,
            // only the PQ-encoded cursor reaches the frame on an HDR output, never an sRGB one
            cursor: !inputs.secure_scene && !inputs.disable_cursor_plane,
            inputs,
        }
    }

    /// the same scene on an output whose scanout carries PQ, where no client buffer can be scanned out
    pub(super) fn with_hdr(self, hdr: bool) -> Self {
        Self::from_inputs(PlanePolicyInputs { hdr, ..self.inputs })
    }

    pub(super) fn inputs(self) -> PlanePolicyInputs {
        self.inputs
    }

    pub(super) fn primary_enabled(self) -> bool {
        self.primary
    }

    pub(super) fn frame_flags(self) -> FrameFlags {
        let mut flags = FrameFlags::empty();
        if self.primary {
            // The pinned Smithay aggregate guard omits ANY; its format check still honors it.
            flags.insert(
                FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
                    | FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY,
            );
        }
        if self.cursor {
            flags.insert(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT);
        }
        flags
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PlanePolicyInputs {
    pub(super) fullscreen: bool,
    pub(super) single_surface: bool,
    pub(super) compositor_opacity_opaque: bool,
    pub(super) constant_alpha_opaque: bool,
    pub(super) has_effect: bool,
    pub(super) secure_scene: bool,
    pub(super) hdr: bool,
    pub(super) disable_cursor_plane: bool,
    pub(super) disable_direct_scanout: bool,
    pub(super) normal_transform: bool,
}

#[cfg(test)]
mod tests {
    use smithay::backend::drm::compositor::FrameFlags;

    use super::{PlanePolicy, PlanePolicyInputs};

    const ELIGIBLE: PlanePolicyInputs = PlanePolicyInputs {
        fullscreen: true,
        single_surface: true,
        compositor_opacity_opaque: true,
        constant_alpha_opaque: true,
        has_effect: false,
        secure_scene: false,
        hdr: false,
        disable_cursor_plane: false,
        disable_direct_scanout: false,
        normal_transform: true,
    };

    #[test]
    fn primary_plane_requires_an_unobstructed_fullscreen_surface() {
        let eligible = PlanePolicy::from_inputs(ELIGIBLE);
        assert!(eligible.primary);
        assert!(
            eligible
                .frame_flags()
                .contains(FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY)
        );

        for blocked in [
            PlanePolicyInputs {
                fullscreen: false,
                ..ELIGIBLE
            },
            PlanePolicyInputs {
                single_surface: false,
                ..ELIGIBLE
            },
            PlanePolicyInputs {
                compositor_opacity_opaque: false,
                ..ELIGIBLE
            },
            PlanePolicyInputs {
                has_effect: true,
                ..ELIGIBLE
            },
            PlanePolicyInputs {
                secure_scene: true,
                ..ELIGIBLE
            },
            PlanePolicyInputs {
                normal_transform: false,
                ..ELIGIBLE
            },
        ] {
            let blocked = PlanePolicy::from_inputs(blocked);
            assert!(!blocked.primary);
            assert!(!blocked.frame_flags().intersects(
                FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
                    | FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY
            ));
        }
    }

    #[test]
    fn primary_admission_does_not_depend_on_cursor_scanout() {
        for disable_direct_scanout in [false, true] {
            for disable_cursor_plane in [false, true] {
                let flags = PlanePolicy::from_inputs(PlanePolicyInputs {
                    disable_direct_scanout,
                    disable_cursor_plane,
                    ..ELIGIBLE
                })
                .frame_flags();
                assert_eq!(
                    flags.intersects(FrameFlags::ALLOW_SCANOUT),
                    !disable_direct_scanout || !disable_cursor_plane
                );
                assert_eq!(
                    flags.contains(FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY),
                    !disable_direct_scanout
                );
                assert_eq!(
                    flags.intersects(
                        FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
                            | FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY
                    ),
                    !disable_direct_scanout
                );
                assert_eq!(
                    flags.contains(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT),
                    !disable_cursor_plane
                );
                assert!(!flags.intersects(FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT));
            }
        }
    }

    #[test]
    fn session_lock_disables_the_cursor_plane() {
        assert!(PlanePolicy::from_inputs(ELIGIBLE).cursor);
        assert!(
            !PlanePolicy::from_inputs(PlanePolicyInputs {
                secure_scene: true,
                ..ELIGIBLE
            })
            .cursor
        );
    }

    #[test]
    fn configured_veto_disables_only_cursor_scanout_and_lock_still_wins() {
        let policy = PlanePolicy::from_inputs(PlanePolicyInputs {
            disable_cursor_plane: true,
            ..ELIGIBLE
        });
        assert!(policy.primary);
        assert!(!policy.cursor);
        assert!(
            !policy
                .frame_flags()
                .contains(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT)
        );
        assert!(
            policy
                .frame_flags()
                .contains(FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY)
        );

        let locked = PlanePolicy::from_inputs(PlanePolicyInputs {
            secure_scene: true,
            ..ELIGIBLE
        });
        assert!(!locked.cursor);
        assert!(!locked.primary);
    }

    #[test]
    fn configured_veto_disables_only_primary_scanout_and_preserves_other_guards() {
        let policy = PlanePolicy::from_inputs(PlanePolicyInputs {
            disable_direct_scanout: true,
            ..ELIGIBLE
        });
        assert!(!policy.primary);
        assert!(policy.cursor);
        assert!(!policy.frame_flags().intersects(
            FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
                | FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY
                | FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT
        ));
        assert!(
            policy
                .frame_flags()
                .contains(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT)
        );

        let locked = PlanePolicy::from_inputs(PlanePolicyInputs {
            secure_scene: true,
            ..ELIGIBLE
        });
        assert!(!locked.primary);
        assert!(!locked.cursor);
    }

    #[test]
    fn compositor_opacity_disables_only_primary_scanout() {
        let policy = PlanePolicy::from_inputs(PlanePolicyInputs {
            compositor_opacity_opaque: false,
            ..ELIGIBLE
        });
        assert!(!policy.primary);
        assert!(policy.cursor);
        assert!(
            policy
                .frame_flags()
                .contains(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT)
        );
    }

    #[test]
    fn protocol_alpha_disables_only_primary_scanout() {
        let policy = PlanePolicy::from_inputs(PlanePolicyInputs {
            constant_alpha_opaque: false,
            ..ELIGIBLE
        });
        assert!(!policy.primary);
        assert!(policy.cursor);
    }

    #[test]
    fn blur_effect_disables_only_primary_scanout() {
        let policy = PlanePolicy::from_inputs(PlanePolicyInputs {
            has_effect: true,
            ..ELIGIBLE
        });
        assert!(!policy.primary);
        assert!(policy.cursor);
    }

    #[test]
    fn hdr_vetoes_client_scanout_but_keeps_the_encoded_cursor_plane() {
        let sdr = PlanePolicy::from_inputs(ELIGIBLE);
        assert!(sdr.primary_enabled());
        let hdr = sdr.with_hdr(true);
        assert!(!hdr.primary_enabled());
        assert_eq!(hdr.frame_flags(), FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT);
        let secure = PlanePolicy::from_inputs(PlanePolicyInputs {
            secure_scene: true,
            ..ELIGIBLE
        });
        assert!(secure.with_hdr(true).frame_flags().is_empty());
        assert_eq!(hdr.with_hdr(false), sdr);
    }
}
