use std::cell::Cell;

use smithay::{
    backend::renderer::utils::RendererSurfaceStateUserData,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::IsAlive,
    wayland::{
        alpha_modifier::AlphaModifierSurfaceCachedState,
        compositor::{SurfaceData, TraversalAction, with_surface_tree_downward},
    },
};

/// Returns whether every mapped surface in the rendered tree has unit protocol alpha.
///
/// Smithay applies `wp_alpha_modifier_v1` while constructing each surface render
/// element. Sweets reads the same committed cache only for the earlier primary-plane
/// admission decision; it does not mirror or mutate client-owned multiplier state.
pub(crate) fn surface_tree_constant_alpha_is_opaque(root: &WlSurface) -> bool {
    if !root.alive() {
        return false;
    }

    let opaque = Cell::new(true);
    with_surface_tree_downward(
        root,
        (),
        |_, states, &()| {
            if surface_has_render_view(states) {
                TraversalAction::DoChildren(())
            } else {
                TraversalAction::SkipChildren
            }
        },
        |_, states, &()| {
            if !surface_has_render_view(states) {
                return;
            }
            if !surface_constant_alpha_is_opaque(states) {
                opaque.set(false);
            }
        },
        |_, _, &()| opaque.get(),
    );
    opaque.get()
}

pub(super) fn surface_constant_alpha_is_opaque(states: &SurfaceData) -> bool {
    let mut modifier = states.cached_state.get::<AlphaModifierSurfaceCachedState>();
    constant_alpha_is_opaque(modifier.current().multiplier())
}

fn surface_has_render_view(states: &SurfaceData) -> bool {
    states
        .data_map
        .get::<RendererSurfaceStateUserData>()
        .and_then(|state| state.lock().ok().and_then(|state| state.view()))
        .is_some()
}

fn constant_alpha_is_opaque(multiplier: Option<u32>) -> bool {
    multiplier.is_none_or(|multiplier| multiplier == u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::constant_alpha_is_opaque;

    #[test]
    fn only_unspecified_or_unit_protocol_alpha_is_plane_opaque() {
        assert!(constant_alpha_is_opaque(None));
        assert!(constant_alpha_is_opaque(Some(u32::MAX)));
        assert!(!constant_alpha_is_opaque(Some(u32::MAX - 1)));
        assert!(!constant_alpha_is_opaque(Some(0)));
    }
}
