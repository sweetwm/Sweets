use crate::shell::{SceneElement, SceneProjectedRun};
use crate::{desktop::overview::OverviewTile, layout::LayoutRect};

pub(super) fn append(
    tile: &OverviewTile,
    elements: &mut Vec<SceneElement>,
    start: usize,
    outputs: &[(&str, LayoutRect, f64)],
    strength: f32,
    dragged: bool,
) {
    let source = elements.split_off(start);
    let mut run = Vec::new();
    for element in source {
        match element {
            SceneElement::Blur(effect) => {
                if strength > 0.0 {
                    flush(tile, &mut run, elements, outputs, strength, dragged);
                    elements.extend(
                        super::blur::project(effect, tile, strength).map(SceneElement::Blur),
                    );
                }
            }
            SceneElement::DimAround(mut dim) => {
                if strength > 0.0 {
                    flush(tile, &mut run, elements, outputs, strength, dragged);
                    dim.fade(strength);
                    elements.push(SceneElement::DimAround(dim));
                }
            }
            SceneElement::Surface(mut surface) => {
                let effects = if strength > 0.0 {
                    surface.retained_protocol_blurs()
                } else {
                    Vec::new()
                };
                surface.protocol_blur = None;
                run.push(SceneElement::Surface(surface));
                if !effects.is_empty() {
                    flush(tile, &mut run, elements, outputs, strength, dragged);
                    elements.extend(
                        effects
                            .into_iter()
                            .filter_map(|effect| super::blur::project(effect, tile, strength))
                            .map(SceneElement::Blur),
                    );
                }
            }
            SceneElement::CloseFade(mut close) => {
                close.effects.clear();
                run.push(SceneElement::CloseFade(close));
            }
            SceneElement::OpenFade(mut open) => {
                open.protocol_blurs.clear();
                open.blur = None;
                open.fallback_blur = None;
                open.destination.protocol_blur = None;
                run.push(SceneElement::OpenFade(open));
            }
            SceneElement::Resize(mut resize) => {
                if strength <= 0.0 {
                    resize.protocol_blurs.clear();
                    resize.blur = None;
                    resize.fallback_blur = None;
                    resize.destination.protocol_blur = None;
                }
                run.push(SceneElement::Resize(resize));
            }
            element => run.push(element),
        }
    }
    flush(tile, &mut run, elements, outputs, strength, dragged);
}

fn flush(
    tile: &OverviewTile,
    run: &mut Vec<SceneElement>,
    elements: &mut Vec<SceneElement>,
    outputs: &[(&str, LayoutRect, f64)],
    strength: f32,
    dragged: bool,
) {
    if run.is_empty() {
        return;
    }
    if dragged {
        elements.push(super::projection::drag_run(
            tile.output_name.clone(),
            tile.projection,
            std::mem::take(run),
        ));
        return;
    }
    let spill = run
        .iter()
        .flat_map(|element| super::spill::elements(tile, element, strength, outputs))
        .collect::<Vec<_>>();
    elements.push(SceneElement::Projected(Box::new(SceneProjectedRun {
        role: crate::shell::ProjectionRole::Workspace,
        output_name: tile.output_name.clone(),
        projection: tile.projection,
        elements: std::mem::take(run),
    })));
    elements.extend(spill);
}
