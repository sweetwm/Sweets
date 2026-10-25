//! the dimmer drawn behind one owner over the rest of its output

use std::collections::HashMap;

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Logical, Rectangle},
};

use super::{BorderFill, SceneBorder, SceneElement, SceneFillKind};
use crate::layout::LayoutRect;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum DimPhase {
    Ordinary,
    Overview,
}

/// one owner's wish to darken what lies below it on its output
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SceneDimAround {
    phase: DimPhase,
    output_name: String,
    bounds: Rectangle<i32, Logical>,
    /// premultiplied, because the renderer draws a solid fill as one
    color: [f32; 4],
    special: bool,
}

impl SceneDimAround {
    pub(crate) fn is_visible(&self) -> bool {
        self.alpha() > 0.0
    }

    pub(crate) fn for_overview(&mut self) {
        self.phase = DimPhase::Overview;
    }

    /// applies a transition to this dimmer's premultiplied color
    pub(crate) fn fade(&mut self, alpha: f32) {
        self.color = self.color.map(|value| value * alpha);
    }

    pub(crate) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(crate) const fn is_special(&self) -> bool {
        self.special
    }

    fn alpha(&self) -> f32 {
        self.color[3]
    }
}

/// what an owner retains so it can keep asking after its live state is gone
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DimAroundRequest {
    output_name: String,
    bounds: LayoutRect,
    color: sweets_config::Rgba,
    special: bool,
}

impl DimAroundRequest {
    /// `None` when the dimmer would draw nothing
    pub(crate) fn new(
        dim: sweets_config::DimAround,
        output_name: &str,
        bounds: LayoutRect,
        special: bool,
    ) -> Option<Self> {
        Some(Self {
            output_name: output_name.to_owned(),
            bounds,
            color: dim.color()?,
            special,
        })
    }

    /// the request at one transition's progress, absent once it is invisible
    pub(crate) fn at(&self, strength: f32) -> Option<SceneElement> {
        let strength = strength.clamp(0.0, 1.0);
        // premultiplied, so the whole colour scales by the progress at once
        let color = crate::shell::appearance::border::premultiplied(self.color)
            .map(|channel| channel * strength);
        (color[3] > 0.0).then(|| {
            SceneElement::DimAround(SceneDimAround {
                phase: DimPhase::Ordinary,
                output_name: self.output_name.clone(),
                bounds: Rectangle::new(self.bounds.location.into(), self.bounds.size.into()),
                color,
                special: self.special,
            })
        })
    }
}

/// retained fill identity for one output contribution
struct OutputDimmer {
    id: Id,
    commit: CommitCounter,
    color: [f32; 4],
    bounds: Rectangle<i32, Logical>,
}

#[derive(Default)]
pub(crate) struct DimAroundFills {
    outputs: HashMap<(String, DimPhase), OutputDimmer>,
}

impl DimAroundFills {
    /// Resolves the strongest request in each output contribution.
    pub(crate) fn resolve(&mut self, elements: &mut Vec<SceneElement>) {
        let mut chosen: Vec<(usize, SceneDimAround)> = Vec::new();
        for (index, element) in elements.iter().enumerate() {
            let SceneElement::DimAround(request) = element else {
                continue;
            };
            match chosen.iter_mut().find(|(_, kept)| {
                kept.output_name == request.output_name && kept.phase == request.phase
            }) {
                Some((_, kept)) if request.alpha() > kept.alpha() => {
                    kept.color = request.color;
                }
                Some(_) => {}
                None => chosen.push((index, request.clone())),
            }
        }
        if chosen.is_empty() {
            return;
        }
        let mut compensation = Vec::new();
        for (front_index, (front_position, front)) in chosen.iter().enumerate() {
            for (back_index, (back_position, back)) in chosen.iter().enumerate() {
                if front_index == back_index
                    || front_position >= back_position
                    || front.output_name != back.output_name
                    || back.alpha() <= 0.0
                {
                    continue;
                }
                let remaining = 1.0 - front.alpha();
                let factor = if remaining > 0.0 {
                    remaining.recip().min(back.alpha().recip())
                } else {
                    0.0
                };
                compensation.push((back_index, factor));
            }
        }
        for (index, factor) in compensation {
            // back contribution compensates for the front contribution's transmittance
            if let Some((_, dim)) = chosen.get_mut(index) {
                dim.fade(factor);
            }
        }
        let mut resolved = chosen
            .into_iter()
            .map(|(index, request)| (index, self.fill(request)))
            .collect::<Vec<_>>();
        let mut index = 0;
        elements.retain_mut(|element| {
            let current = index;
            index += 1;
            if !matches!(element, SceneElement::DimAround(_)) {
                return true;
            }
            let Some(position) = resolved.iter().position(|(first, _)| *first == current) else {
                return false;
            };
            *element = SceneElement::Border(resolved.swap_remove(position).1);
            true
        });
    }

    fn fill(&mut self, request: SceneDimAround) -> SceneBorder {
        let dimmer = self
            .outputs
            .entry((request.output_name.clone(), request.phase))
            .or_insert_with(|| OutputDimmer {
                id: Id::new(),
                commit: CommitCounter::default(),
                color: request.color,
                bounds: request.bounds,
            });
        if dimmer.color != request.color || dimmer.bounds != request.bounds {
            dimmer.color = request.color;
            dimmer.bounds = request.bounds;
            dimmer.commit.increment();
        }
        SceneBorder {
            clip: None,
            id: dimmer.id.clone(),
            commit: dimmer.commit,
            kind: SceneFillKind::Whole,
            fill: BorderFill::solid(request.color.into()),
            geometry: request.bounds,
            shape: request.bounds,
            content: request.bounds,
            content_radius: sweets_config::CornerRadius::default(),
            outer_radius: None,
            width: 0,
            primary: true,
            output_name: request.output_name,
            exclusive_output: true,
            snapshot_owner: None,
            special: request.special,
        }
    }

    /// forgets an output that no longer exists
    pub(crate) fn retain_outputs(&mut self, live: impl Fn(&str) -> bool) {
        self.outputs.retain(|(name, _), _| live(name));
    }
}

#[cfg(test)]
mod tests {
    use super::{DimAroundFills, DimAroundRequest, SceneElement};
    use crate::layout::LayoutRect;

    fn request(output: &str, color: &str, special: bool) -> DimAroundRequest {
        let color = sweets_config::load_source(
            std::path::Path::new("/test/dim.lua"),
            format!(r#"sweets.layer_rule({{ namespace = "x", dim_around = "{color}" }})"#)
                .as_bytes(),
        )
        .map(|config| config.layer_rules()[0].policy().dim_around())
        .ok()
        .flatten()
        .unwrap_or_default();
        DimAroundRequest::new(color, output, LayoutRect::new((0, 0), (10, 10)), special)
            .unwrap_or_else(|| panic!("{color:?} draws something"))
    }

    fn dimmers(elements: &[SceneElement]) -> Vec<(usize, &str, f32)> {
        elements
            .iter()
            .enumerate()
            .filter_map(|(index, element)| match element {
                SceneElement::Border(border) => Some((
                    index,
                    border.output_name.as_str(),
                    border.fill.solid_color().a(),
                )),
                _ => None,
            })
            .collect()
    }

    /// a dimmed launcher over the shown special workspace darkens the desktop
    /// once, at the topmost owner, with the strongest colour either asked for
    #[test]
    fn requests_on_one_output_compose_to_one_dimmer() {
        let mut fills = DimAroundFills::default();
        let top = request("A", "#00000040", false);
        let lower = request("A", "#000000C0", true);
        let other = request("B", "#00000080", false);
        let mut elements = [
            top.at(1.0),
            other.at(1.0),
            lower.at(1.0),
            // an invisible request contributes nothing
            lower.at(0.0),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        fills.resolve(&mut elements);

        let resolved = dimmers(&elements);
        assert_eq!(elements.len(), 2, "one dimmer per output survives");
        assert_eq!(
            resolved[0].0, 0,
            "the dimmer stands where the topmost owner asked"
        );
        assert_eq!(resolved[0].1, "A");
        assert!((resolved[0].2 - 0xC0 as f32 / 255.0).abs() < 1e-6);
        assert_eq!(resolved[1].1, "B");
    }
}
