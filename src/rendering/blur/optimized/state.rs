use smithay::{
    backend::renderer::{
        element::{Element, surface::WaylandSurfaceRenderElement},
        gles::GlesRenderer,
        utils::CommitCounter,
    },
    utils::{Physical, Rectangle, Scale, Transform},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SourceState {
    id: smithay::backend::renderer::element::Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    transform: Transform,
    alpha_bits: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SourceChange {
    None,
    Content,
    Topology,
}

/// how `elements` differs from what this state was last built from
fn classify(
    current: &[SourceState],
    elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
    scale: f64,
) -> SourceChange {
    let scale = Scale::from(scale);
    let topology_matches = current.len() == elements.len()
        && current.iter().zip(elements).all(|(state, element)| {
            state.id == *element.id()
                && state.geometry == element.geometry(scale)
                && state.transform == element.transform()
                && state.alpha_bits == element.alpha().to_bits()
        });
    let content_matches = topology_matches
        && current
            .iter()
            .zip(elements)
            .all(|(state, element)| state.commit == element.current_commit());
    classify_source_change(topology_matches, content_matches)
}

/// whether `elements` is exactly what this state was built from
pub(super) fn source_matches(
    current: &[SourceState],
    elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
    scale: f64,
) -> bool {
    classify(current, elements, scale) == SourceChange::None
}

pub(super) fn update_source_state(
    current: &mut Vec<SourceState>,
    elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
    scale: f64,
) -> SourceChange {
    let change = classify(current, elements, scale);
    if change == SourceChange::None {
        return SourceChange::None;
    }
    let scale = Scale::from(scale);
    current.clear();
    current.extend(elements.iter().map(|element| SourceState {
        id: element.id().clone(),
        commit: element.current_commit(),
        geometry: element.geometry(scale),
        transform: element.transform(),
        alpha_bits: element.alpha().to_bits(),
    }));
    change
}

fn classify_source_change(topology_matches: bool, content_matches: bool) -> SourceChange {
    debug_assert!(!content_matches || topology_matches);
    match (topology_matches, content_matches) {
        (_, true) => SourceChange::None,
        (true, false) => SourceChange::Content,
        (false, false) => SourceChange::Topology,
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceChange, classify_source_change};

    #[test]
    fn content_only_commits_do_not_become_retry_generations() {
        assert_eq!(classify_source_change(true, false), SourceChange::Content);
        assert_eq!(classify_source_change(false, false), SourceChange::Topology);
        assert_eq!(classify_source_change(true, true), SourceChange::None);
    }
}
