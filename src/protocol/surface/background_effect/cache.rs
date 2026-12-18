//! commit-synchronized, bounded background-effect region cache.

use std::sync::{Arc, Mutex};

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    reexports::{
        wayland_protocols::ext::background_effect::v1::server::ext_background_effect_manager_v1::Capability,
        wayland_server::{DisplayHandle, Resource, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Rectangle},
    wayland::{
        background_effect::{BackgroundEffectSurfaceCachedState, ExtBackgroundEffectHandler},
        compositor::{
            Cacheable, RegionAttributes, SurfaceData, TraversalAction, add_post_commit_hook,
            with_states, with_surface_tree_downward,
        },
    },
};
use tracing::warn;

use super::super::super::State;
use super::region::{self, ProcessedRegion};

#[derive(Clone, Debug)]
pub(crate) struct CommittedBlurRegion {
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) rects: Arc<Vec<Rectangle<i32, Logical>>>,
}

#[derive(Default)]
struct BlurRegionChanged(bool);

impl Cacheable for BlurRegionChanged {
    fn commit(&mut self, _display: &DisplayHandle) -> Self {
        std::mem::take(self)
    }

    fn merge_into(self, into: &mut Self, _display: &DisplayHandle) {
        into.0 |= self.0;
    }
}

#[derive(Debug)]
struct ProcessedRegionData(Mutex<ProcessedRegionInner>);

#[derive(Debug)]
struct ProcessedRegionInner {
    hook_registered: bool,
    current: ProcessedRegion,
    complexity_reported: bool,
    id: Id,
    commit: CommitCounter,
    visual_key: Option<u64>,
}

impl Default for ProcessedRegionData {
    fn default() -> Self {
        Self(Mutex::new(ProcessedRegionInner {
            hook_registered: false,
            current: ProcessedRegion::Unset,
            complexity_reported: false,
            id: Id::new(),
            commit: CommitCounter::default(),
            visual_key: None,
        }))
    }
}

pub(crate) fn committed_blur_region(states: &SurfaceData) -> Option<CommittedBlurRegion> {
    let data = states.data_map.get::<ProcessedRegionData>()?;
    let inner = data
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let ProcessedRegion::Ready(rects) = &inner.current else {
        return None;
    };
    Some(CommittedBlurRegion {
        id: inner.id.clone(),
        commit: inner.commit,
        rects: Arc::clone(rects),
    })
}

pub(crate) fn committed_blur_region_for_render(
    states: &SurfaceData,
    visual_key: u64,
) -> Option<CommittedBlurRegion> {
    let data = states.data_map.get::<ProcessedRegionData>()?;
    let mut inner = data
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let ProcessedRegion::Ready(rects) = &inner.current else {
        return None;
    };
    let rects = Arc::clone(rects);
    if inner.visual_key != Some(visual_key) {
        inner.visual_key = Some(visual_key);
        inner.commit.increment();
    }
    Some(CommittedBlurRegion {
        id: inner.id.clone(),
        commit: inner.commit,
        rects,
    })
}

pub(crate) fn surface_tree_has_blur(surface: &WlSurface) -> bool {
    let found = std::cell::Cell::new(false);
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| {
            found.set(
                found.get()
                    || committed_blur_region(states).is_some_and(|region| !region.rects.is_empty()),
            );
        },
        |_, _, _| !found.get(),
    );
    found.get()
}

pub(super) fn mark_pending(surface: &WlSurface) {
    let register = with_states(surface, |states| {
        states.cached_state.get::<BlurRegionChanged>().pending().0 = true;
        let data = states
            .data_map
            .get_or_insert_threadsafe(ProcessedRegionData::default);
        let mut inner = data
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if inner.hook_registered {
            false
        } else {
            inner.hook_registered = true;
            true
        }
    });
    if register {
        add_post_commit_hook::<State, _>(surface, |state, _display, surface| {
            let changed = with_states(surface, |states| {
                // consume only the marker applied with this commit
                if !std::mem::take(&mut states.cached_state.get::<BlurRegionChanged>().current().0)
                {
                    return false;
                }
                let Some(data) = states.data_map.get::<ProcessedRegionData>() else {
                    return false;
                };
                let mut inner = data
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut cached = states
                    .cached_state
                    .get::<BackgroundEffectSurfaceCachedState>();
                let next = region::process(cached.current().blur_region.as_ref());
                if next == inner.current {
                    return false;
                }
                if next == ProcessedRegion::TooComplex && !inner.complexity_reported {
                    warn!(
                        surface = ?surface.id(),
                        operation_limit = region::MAX_REGION_OPERATIONS,
                        rectangle_limit = region::MAX_REGION_RECTANGLES,
                        "ignored an over-complex background-effect region"
                    );
                    inner.complexity_reported = true;
                } else if next != ProcessedRegion::TooComplex {
                    inner.complexity_reported = false;
                }
                inner.current = next;
                inner.commit.increment();
                true
            });
            if changed && state.surface_is_visible(surface) {
                state.redraw_requested = true;
            }
        });
    }
}

impl ExtBackgroundEffectHandler for State {
    fn capabilities(&self) -> Capability {
        Capability::Blur
    }

    fn set_blur_region(&mut self, surface: WlSurface, _region: RegionAttributes) {
        mark_pending(&surface);
    }

    fn unset_blur_region(&mut self, surface: WlSurface) {
        mark_pending(&surface);
    }
}
