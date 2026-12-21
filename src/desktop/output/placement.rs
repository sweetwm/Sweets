use std::{error::Error, fmt};

use sweets_config::{
    Direction, MonitorAlignment, MonitorIdentity, MonitorPosition, MonitorRule,
    applicable_monitor_rule, resolve_monitor_preference,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OutputPlacementInput {
    name: String,
    size: (i32, i32),
}

impl OutputPlacementInput {
    pub(crate) fn new(name: String, size: (i32, i32)) -> Self {
        Self { name, size }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OutputPlacement {
    name: String,
    location: (i32, i32),
}

impl OutputPlacement {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn location(&self) -> (i32, i32) {
        self.location
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum OutputPlacementError {
    DuplicateOutput(String),
    InvalidSize {
        output: String,
        size: (i32, i32),
    },
    CoordinateOverflow {
        output: String,
    },
    Overlap {
        first: OverlappingOutput,
        second: OverlappingOutput,
    },
}

impl fmt::Display for OutputPlacementError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateOutput(output) => {
                write!(formatter, "active output name `{output}` is not unique")
            }
            Self::InvalidSize { output, size } => write!(
                formatter,
                "active output `{output}` has invalid logical size {}x{}",
                size.0, size.1
            ),
            Self::CoordinateOverflow { output } => {
                write!(
                    formatter,
                    "logical rectangle for output `{output}` overflows"
                )
            }
            Self::Overlap { first, second } => write!(
                formatter,
                "configured output {first} overlaps configured output {second}"
            ),
        }
    }
}

/// one side of an overlap, with the logical rectangle it actually occupies
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OverlappingOutput {
    name: String,
    location: (i32, i32),
    size: (i32, i32),
}

impl OverlappingOutput {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for OverlappingOutput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "`{}` at ({}, {}) sized {}x{} logical",
            self.name, self.location.0, self.location.1, self.size.0, self.size.1
        )
    }
}

impl Error for OutputPlacementError {}

pub(crate) fn resolve_output_placements<'a>(
    mut inputs: Vec<OutputPlacementInput>,
    rules: &[MonitorRule],
    identities: impl Iterator<Item = MonitorIdentity<'a>> + Clone,
) -> Result<Vec<OutputPlacement>, OutputPlacementError> {
    inputs.sort_by(|first, second| first.name.cmp(&second.name));
    if let Some(pair) = inputs.windows(2).find(|pair| pair[0].name == pair[1].name) {
        return Err(OutputPlacementError::DuplicateOutput(pair[0].name.clone()));
    }
    for input in &inputs {
        if input.size.0 <= 0 || input.size.1 <= 0 {
            return Err(OutputPlacementError::InvalidSize {
                output: input.name.clone(),
                size: input.size,
            });
        }
    }
    let active = inputs
        .iter()
        .map(|input| {
            identities
                .clone()
                .find(|identity| identity.connector == input.name)
                .unwrap_or(MonitorIdentity {
                    connector: &input.name,
                    make: None,
                    model: None,
                    serial: None,
                })
        })
        .collect::<Vec<_>>();
    let mut requests = inputs
        .iter()
        .zip(&active)
        .map(|(input, identity)| {
            let position = applicable_monitor_rule(rules, identity).and_then(MonitorRule::position);
            let anchor = match position {
                Some(MonitorPosition::Relative { anchor, .. }) => {
                    let resolved = resolve_monitor_preference(
                        std::slice::from_ref(anchor),
                        active.iter().copied(),
                    );
                    if resolved.is_none() {
                        tracing::debug!(
                            output = input.name,
                            ?anchor,
                            "relative monitor reference is unavailable; using automatic placement"
                        );
                    }
                    resolved.and_then(|name| {
                        active
                            .iter()
                            .position(|identity| identity.connector == name)
                    })
                }
                _ => None,
            };
            PlacementRequest {
                input,
                position,
                anchor,
            }
        })
        .collect::<Vec<_>>();
    break_cycles(&mut requests);
    place_outputs(&requests)
}

struct PlacementRequest<'a> {
    input: &'a OutputPlacementInput,
    position: Option<&'a MonitorPosition>,
    anchor: Option<usize>,
}

fn break_cycles(requests: &mut [PlacementRequest<'_>]) {
    // Anchor indices come from the same active list as the requests.
    for start in 0..requests.len() {
        let mut path = Vec::<usize>::new();
        let mut current = start;
        while let Some(next) = requests[current].anchor {
            if let Some(first) = path.iter().position(|&seen| seen == current) {
                let cycle = &path[first..];
                let names = cycle
                    .iter()
                    .map(|&index| requests[index].input.name.as_str())
                    .collect::<Vec<_>>();
                tracing::warn!(outputs = ?names, "relative monitor positions form a cycle; using automatic placement for its members");
                for &index in cycle {
                    requests[index].anchor = None;
                }
                break;
            }
            path.push(current);
            current = next;
        }
    }
}

fn place_outputs(
    requests: &[PlacementRequest<'_>],
) -> Result<Vec<OutputPlacement>, OutputPlacementError> {
    let mut placed = Vec::with_capacity(requests.len());
    for (index, request) in requests.iter().enumerate() {
        if let Some(MonitorPosition::Absolute(location)) = request.position {
            place_group(requests, index, *location, false, &mut placed)?;
        }
    }
    for (index, request) in requests.iter().enumerate() {
        if request.anchor.is_none()
            && !matches!(request.position, Some(MonitorPosition::Absolute(_)))
        {
            place_group(requests, index, (0, 0), true, &mut placed)?;
        }
    }
    Ok(placed
        .into_iter()
        .map(|(index, rect)| OutputPlacement {
            name: requests[index].input.name.clone(),
            location: rect.location(),
        })
        .collect())
}

fn place_group(
    requests: &[PlacementRequest<'_>],
    root: usize,
    location: (i32, i32),
    automatic: bool,
    placed: &mut Vec<(usize, PlacementRectangle)>,
) -> Result<(), OutputPlacementError> {
    let mut group = vec![(
        root,
        PlacementRectangle::new(
            (i64::from(location.0), i64::from(location.1)),
            requests[root].input.size,
        ),
    )];
    let mut cursor = 0;
    while let Some((parent, rectangle)) = group.get(cursor).copied() {
        for (index, request) in requests.iter().enumerate() {
            if request.anchor == Some(parent)
                && let Some(MonitorPosition::Relative {
                    direction, align, ..
                }) = request.position
            {
                let size = request.input.size;
                group.push((index, rectangle.adjacent(size, *direction, *align)));
            }
        }
        cursor += 1;
    }
    // Reserve the whole group before placing the next automatic output.
    let offset = if automatic {
        let right_edge = placed.iter().map(|(_, rect)| rect.right).max();
        let left_edge = group
            .iter()
            .map(|(_, rect)| rect.left)
            .min()
            .unwrap_or_default();
        right_edge.map_or(0, |right| right - left_edge)
    } else {
        0
    };
    for (index, mut rect) in group {
        rect.left += offset;
        rect.right += offset;
        let input = requests[index].input;
        if !rect.fits() {
            return Err(OutputPlacementError::CoordinateOverflow {
                output: input.name.clone(),
            });
        }
        if let Some((other, overlapped)) = placed
            .iter()
            .find(|(_, candidate)| rect.overlaps(*candidate))
        {
            return Err(OutputPlacementError::Overlap {
                first: OverlappingOutput {
                    name: requests[*other].input.name.clone(),
                    location: overlapped.location(),
                    size: requests[*other].input.size,
                },
                second: OverlappingOutput {
                    name: input.name.clone(),
                    location: rect.location(),
                    size: input.size,
                },
            });
        }
        placed.push((index, rect));
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct PlacementRectangle {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl PlacementRectangle {
    fn new((left, top): (i64, i64), size: (i32, i32)) -> Self {
        Self {
            left,
            top,
            right: left + i64::from(size.0),
            bottom: top + i64::from(size.1),
        }
    }

    fn adjacent(self, size: (i32, i32), direction: Direction, align: MonitorAlignment) -> Self {
        let along_edge = |start, available: i64, length| {
            let spare = available - i64::from(length);
            start
                + match align {
                    MonitorAlignment::Start => 0,
                    MonitorAlignment::Center => spare.div_euclid(2),
                    MonitorAlignment::End => spare,
                }
        };
        let x = along_edge(self.left, self.right - self.left, size.0);
        let y = along_edge(self.top, self.bottom - self.top, size.1);
        let origin = match direction {
            Direction::Left => (self.left - i64::from(size.0), y),
            Direction::Right => (self.right, y),
            Direction::Up => (x, self.top - i64::from(size.1)),
            Direction::Down => (x, self.bottom),
        };
        Self::new(origin, size)
    }

    fn fits(self) -> bool {
        self.left >= i64::from(i32::MIN)
            && self.top >= i64::from(i32::MIN)
            && self.right <= i64::from(i32::MAX)
            && self.bottom <= i64::from(i32::MAX)
    }

    fn location(self) -> (i32, i32) {
        // Every rectangle in the final layout has passed fits().
        (self.left as i32, self.top as i32)
    }

    fn overlaps(self, other: Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn rules(source: &[u8]) -> sweets_config::Config {
        sweets_config::load_source(Path::new("placement-test.lua"), source)
            .unwrap_or_else(|error| panic!("test config must load: {error}"))
    }

    #[test]
    fn explicit_outputs_precede_deterministic_automatic_placement() {
        let config = rules(
            br#"
                sweets.monitor("top", { position = { 0, -600 } })
                sweets.monitor("left", { position = { -800, 0 } })
            "#,
        );
        let placements = resolve_output_placements(
            vec![
                OutputPlacementInput::new("right".to_owned(), (1_000, 700)),
                OutputPlacementInput::new("left".to_owned(), (800, 600)),
                OutputPlacementInput::new("center".to_owned(), (900, 600)),
                OutputPlacementInput::new("top".to_owned(), (800, 600)),
            ],
            config.monitor_rules(),
            std::iter::empty(),
        )
        .unwrap_or_else(|error| panic!("placement must resolve: {error}"));

        assert_eq!(
            placements,
            [
                OutputPlacement {
                    name: "left".to_owned(),
                    location: (-800, 0),
                },
                OutputPlacement {
                    name: "top".to_owned(),
                    location: (0, -600),
                },
                OutputPlacement {
                    name: "center".to_owned(),
                    location: (800, 0),
                },
                OutputPlacement {
                    name: "right".to_owned(),
                    location: (1_700, 0),
                },
            ]
        );
    }

    #[test]
    fn overlapping_or_overflowing_config_is_rejected_atomically() {
        let overlapping = rules(
            br#"
                sweets.monitor("one", { position = { 0, 0 } })
                sweets.monitor("two", { position = { 500, 0 } })
            "#,
        );
        let inputs = vec![
            OutputPlacementInput::new("one".to_owned(), (800, 600)),
            OutputPlacementInput::new("two".to_owned(), (800, 600)),
        ];
        let rejected =
            resolve_output_placements(inputs, overlapping.monitor_rules(), std::iter::empty());
        assert!(matches!(
            rejected,
            Err(OutputPlacementError::Overlap { .. })
        ));
        let Err(error) = rejected else {
            panic!("overlapping placement must be rejected");
        };
        assert_eq!(
            error.to_string(),
            "configured output `one` at (0, 0) sized 800x600 logical \
             overlaps configured output `two` at (500, 0) sized 800x600 logical"
        );

        let overflow = rules(br#"sweets.monitor("one", { position = { 2147483647, 0 } })"#);
        assert!(matches!(
            resolve_output_placements(
                vec![OutputPlacementInput::new("one".to_owned(), (1, 1))],
                overflow.monitor_rules(),
                std::iter::empty(),
            ),
            Err(OutputPlacementError::CoordinateOverflow { .. })
        ));
    }

    type NamedPosition = (String, (i32, i32));

    fn positions(
        source: &[u8],
        inputs: &[(&str, (i32, i32))],
        identities: &[MonitorIdentity<'_>],
    ) -> Result<Vec<NamedPosition>, OutputPlacementError> {
        resolve_output_placements(
            inputs
                .iter()
                .map(|&(name, size)| OutputPlacementInput::new(name.to_owned(), size))
                .collect(),
            rules(source).monitor_rules(),
            identities.iter().copied(),
        )
        .map(|positions| {
            positions
                .into_iter()
                .map(|position| (position.name, position.location))
                .collect()
        })
    }

    #[test]
    fn relative_chains_align_to_the_actual_logical_edges() {
        let actual = positions(
            br#"
                sweets.monitor("c", { position = { above = "b", align = "end" } })
                sweets.monitor("b", { position = { right_of = "z", align = "center" } })
                sweets.monitor("z", { position = { 100, -20 } })
            "#,
            &[("c", (400, 350)), ("b", (600, 601)), ("z", (1000, 800))],
            &[],
        )
        .expect("relative chain");
        assert_eq!(
            actual,
            [
                ("z".to_owned(), (100, -20)),
                ("b".to_owned(), (1100, 79)),
                ("c".to_owned(), (1300, -271)),
            ]
        );
    }

    #[test]
    fn automatic_placement_reserves_the_width_of_a_relative_group() {
        let actual = positions(
            br#"sweets.monitor("a", { position = { left_of = "z" } })"#,
            &[("a", (400, 350)), ("b", (600, 600)), ("z", (1000, 800))],
            &[],
        )
        .expect("automatic group");
        assert_eq!(
            actual,
            [
                ("b".to_owned(), (0, 0)),
                ("z".to_owned(), (1000, 0)),
                ("a".to_owned(), (600, 0)),
            ]
        );
    }

    #[test]
    fn description_cycles_fall_back_and_keep_dependents_attached() {
        let actual = positions(
            br#"
                sweets.monitor("a", { position = { right_of = { serial = "B" } } })
                sweets.monitor("b", { position = { left_of = "a" } })
                sweets.monitor("c", { position = { below = "a" } })
            "#,
            &[("c", (400, 350)), ("b", (600, 600)), ("a", (800, 600))],
            &[MonitorIdentity {
                connector: "b",
                make: None,
                model: None,
                serial: Some("B"),
            }],
        )
        .expect("cyclic outputs recover");
        assert_eq!(
            actual,
            [
                ("a".to_owned(), (0, 0)),
                ("c".to_owned(), (0, 600)),
                ("b".to_owned(), (800, 0)),
            ]
        );
    }

    #[test]
    fn a_relative_overlap_reports_the_actual_rectangles() {
        let error = positions(
            br#"
                sweets.monitor("a", { position = { 0, 0 } })
                sweets.monitor("b", { position = { right_of = "a" } })
                sweets.monitor("c", { position = { right_of = "a" } })
            "#,
            &[("c", (400, 350)), ("b", (600, 600)), ("a", (800, 600))],
            &[],
        )
        .expect_err("two monitors request the same edge");
        assert_eq!(
            error.to_string(),
            "configured output `b` at (800, 0) sized 600x600 logical \
             overlaps configured output `c` at (800, 0) sized 400x350 logical"
        );
    }
}
