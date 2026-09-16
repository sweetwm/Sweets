use std::{error::Error, fmt};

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

pub(crate) fn resolve_output_placements(
    inputs: Vec<OutputPlacementInput>,
    rules: &[sweets_config::MonitorRule],
) -> Result<Vec<OutputPlacement>, OutputPlacementError> {
    let mut inputs = inputs;
    inputs.sort_by(|first, second| first.name.cmp(&second.name));
    if let Some(duplicate) = inputs
        .windows(2)
        .find(|pair| pair[0].name == pair[1].name)
        .map(|pair| pair[0].name.clone())
    {
        return Err(OutputPlacementError::DuplicateOutput(duplicate));
    }
    for input in &inputs {
        if input.size.0 <= 0 || input.size.1 <= 0 {
            return Err(OutputPlacementError::InvalidSize {
                output: input.name.clone(),
                size: input.size,
            });
        }
    }
    inputs.sort_by_key(|input| {
        rule_for(rules, &input.name)
            .and_then(|rule| rule.position())
            .is_none()
    });

    let mut placements = Vec::with_capacity(inputs.len());
    let mut explicit_rectangles: Vec<(String, CheckedRectangle)> = Vec::new();
    let mut automatic_x = None;
    for input in inputs {
        if let Some(position) = rule_for(rules, &input.name).and_then(|rule| rule.position()) {
            let rectangle = CheckedRectangle::new(&input.name, position, input.size)?;
            if let Some((other, overlapped)) = explicit_rectangles
                .iter()
                .find(|(_, candidate)| rectangle.overlaps(*candidate))
            {
                return Err(OutputPlacementError::Overlap {
                    first: OverlappingOutput {
                        name: other.clone(),
                        location: (overlapped.left, overlapped.top),
                        size: overlapped.size(),
                    },
                    second: OverlappingOutput {
                        name: input.name,
                        location: position,
                        size: input.size,
                    },
                });
            }
            automatic_x =
                Some(automatic_x.map_or(rectangle.right, |right: i32| right.max(rectangle.right)));
            explicit_rectangles.push((input.name.clone(), rectangle));
            placements.push(OutputPlacement {
                name: input.name,
                location: position,
            });
            continue;
        }

        let x = automatic_x.unwrap_or(0);
        let rectangle = CheckedRectangle::new(&input.name, (x, 0), input.size)?;
        automatic_x = Some(rectangle.right);
        placements.push(OutputPlacement {
            name: input.name,
            location: (x, 0),
        });
    }
    Ok(placements)
}

fn rule_for<'a>(
    rules: &'a [sweets_config::MonitorRule],
    name: &str,
) -> Option<&'a sweets_config::MonitorRule> {
    rules.iter().find(|rule| rule.connector() == Some(name))
}

#[derive(Clone, Copy)]
struct CheckedRectangle {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl CheckedRectangle {
    fn size(self) -> (i32, i32) {
        (self.right - self.left, self.bottom - self.top)
    }

    fn new(
        output: &str,
        location: (i32, i32),
        size: (i32, i32),
    ) -> Result<Self, OutputPlacementError> {
        let right = location.0.checked_add(size.0).ok_or_else(|| {
            OutputPlacementError::CoordinateOverflow {
                output: output.to_owned(),
            }
        })?;
        let bottom = location.1.checked_add(size.1).ok_or_else(|| {
            OutputPlacementError::CoordinateOverflow {
                output: output.to_owned(),
            }
        })?;
        Ok(Self {
            left: location.0,
            top: location.1,
            right,
            bottom,
        })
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
        let rejected = resolve_output_placements(inputs, overlapping.monitor_rules());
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
            ),
            Err(OutputPlacementError::CoordinateOverflow { .. })
        ));
    }
}
