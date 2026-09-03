//! Animation curves and the parse-time registry of their names

pub(crate) mod lua;

/// Validated CSS cubic-bezier control points `(x1, y1, x2, y2)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationCurve {
    control_points: [f64; 4],
}

impl AnimationCurve {
    pub const DEFAULT: Self = Self::from_points([0.33, 1.0, 0.68, 1.0]);

    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Option<Self> {
        let points = [x1, y1, x2, y2];
        (points.iter().all(|point| point.is_finite())
            && (0.0..=1.0).contains(&x1)
            && (0.0..=1.0).contains(&x2)
            && (-4.0..=4.0).contains(&y1)
            && (-4.0..=4.0).contains(&y2))
        .then_some(Self {
            control_points: points,
        })
    }

    pub const fn control_points(self) -> [f64; 4] {
        self.control_points
    }

    const fn from_points(control_points: [f64; 4]) -> Self {
        Self { control_points }
    }
}

// Construction rejects non-finite values, so equality is reflexive.
impl Eq for AnimationCurve {}

impl Default for AnimationCurve {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub(crate) const BUILTIN: [(&str, AnimationCurve); 6] = [
    ("default", AnimationCurve::DEFAULT),
    ("linear", AnimationCurve::from_points([0.0, 0.0, 1.0, 1.0])),
    ("ease", AnimationCurve::from_points([0.25, 0.1, 0.25, 1.0])),
    (
        "ease_in",
        AnimationCurve::from_points([0.42, 0.0, 1.0, 1.0]),
    ),
    (
        "ease_out",
        AnimationCurve::from_points([0.0, 0.0, 0.58, 1.0]),
    ),
    (
        "ease_in_out",
        AnimationCurve::from_points([0.42, 0.0, 0.58, 1.0]),
    ),
];

/// Why a `sweets.curve` declaration was refused
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CurveNameError {
    /// Empty, over-long, or not made of letters, digits, `_` and `-`
    Malformed,
    /// One of [`BUILTIN`], which every configuration may rely on meaning
    /// the same thing
    Builtin,
    /// Already declared by this same layer
    Duplicate,
    /// The registry is full
    Limit,
}

/// Names declared by the configuration, resolved while it is still running
#[derive(Debug, Default)]
pub(crate) struct CurveRegistry {
    entries: Vec<Entry>,
    layer: usize,
}

#[derive(Debug)]
struct Entry {
    name: String,
    curve: AnimationCurve,
    layer: usize,
}

impl CurveRegistry {
    /// Bounds what an untrusted configuration can make the registry hold
    pub(crate) const LIMIT: usize = 32;
    const NAME_LIMIT_BYTES: usize = 64;

    pub(crate) fn begin_layer(&mut self) {
        self.layer += 1;
    }

    pub(crate) fn declare(
        &mut self,
        name: &str,
        curve: AnimationCurve,
    ) -> Result<(), CurveNameError> {
        if !Self::name_is_wellformed(name) {
            return Err(CurveNameError::Malformed);
        }
        if BUILTIN.iter().any(|(builtin, _)| *builtin == name) {
            return Err(CurveNameError::Builtin);
        }
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.name == name) {
            if entry.layer == self.layer {
                return Err(CurveNameError::Duplicate);
            }
            entry.curve = curve;
            entry.layer = self.layer;
            return Ok(());
        }
        if self.entries.len() >= Self::LIMIT {
            return Err(CurveNameError::Limit);
        }
        self.entries.push(Entry {
            name: name.to_owned(),
            curve,
            layer: self.layer,
        });
        Ok(())
    }

    pub(crate) fn get(&self, name: &str) -> Option<AnimationCurve> {
        BUILTIN
            .iter()
            .find(|(builtin, _)| *builtin == name)
            .map(|(_, curve)| *curve)
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|entry| entry.name == name)
                    .map(|entry| entry.curve)
            })
    }

    /// Every name a `curve = "..."` could resolve to right now, for an error
    /// message: a misspelling and a use before its declaration look identical
    /// otherwise
    pub(crate) fn known_names(&self) -> String {
        BUILTIN
            .iter()
            .map(|(name, _)| *name)
            .chain(self.entries.iter().map(|entry| entry.name.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn name_is_wellformed(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= Self::NAME_LIMIT_BYTES
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    }
}

#[cfg(test)]
mod tests {
    use super::{AnimationCurve, BUILTIN, CurveNameError, CurveRegistry};

    #[test]
    fn builtin_curves_are_within_the_validated_range() {
        for (name, curve) in BUILTIN {
            let [x1, y1, x2, y2] = curve.control_points();
            assert_eq!(
                AnimationCurve::new(x1, y1, x2, y2),
                Some(curve),
                "builtin curve `{name}` is outside the validated range"
            );
        }
    }

    #[test]
    fn a_later_layer_redeclares_what_one_layer_may_not() {
        let mine = AnimationCurve::new(0.2, 0.3, 0.7, 0.8).expect("valid test curve");
        let theirs = AnimationCurve::new(0.1, 0.2, 0.3, 0.4).expect("valid test curve");
        let mut registry = CurveRegistry::default();

        assert_eq!(registry.declare("mine", mine), Ok(()));
        assert_eq!(
            registry.declare("mine", theirs),
            Err(CurveNameError::Duplicate)
        );
        assert_eq!(registry.get("mine"), Some(mine));

        registry.begin_layer();
        assert_eq!(registry.declare("mine", theirs), Ok(()));
        assert_eq!(registry.get("mine"), Some(theirs));
    }

    #[test]
    fn reserved_and_malformed_names_and_the_bound_are_refused() {
        let curve = AnimationCurve::DEFAULT;
        let mut registry = CurveRegistry::default();

        assert_eq!(
            registry.declare("linear", curve),
            Err(CurveNameError::Builtin)
        );
        assert_eq!(registry.declare("", curve), Err(CurveNameError::Malformed));
        assert_eq!(
            registry.declare("my curve", curve),
            Err(CurveNameError::Malformed)
        );

        for index in 0..CurveRegistry::LIMIT {
            assert_eq!(registry.declare(&format!("curve{index}"), curve), Ok(()));
        }
        assert_eq!(
            registry.declare("one-too-many", curve),
            Err(CurveNameError::Limit)
        );
        // The bound is on distinct names, so a layer may still overlay one
        registry.begin_layer();
        assert_eq!(registry.declare("curve0", curve), Ok(()));
    }
}
