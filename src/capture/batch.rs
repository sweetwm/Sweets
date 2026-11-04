use super::{CaptureOutcome, CaptureTarget};

struct BatchReadback {
    target: CaptureTarget,
    kind: sweets_config::CaptureKind,
    outcome: CaptureOutcome,
}

/// immutable output pixels shared only while one pending batch is submitted
#[derive(Default)]
pub(crate) struct BatchReadbacks(Vec<BatchReadback>);

impl BatchReadbacks {
    pub(crate) fn get(
        &self,
        target: &CaptureTarget,
        kind: sweets_config::CaptureKind,
    ) -> Option<CaptureOutcome> {
        self.0
            .iter()
            .find(|entry| entry.target == *target && entry.kind == kind)
            .map(|entry| entry.outcome.clone())
    }

    pub(crate) fn insert(
        &mut self,
        target: CaptureTarget,
        kind: sweets_config::CaptureKind,
        outcome: &CaptureOutcome,
    ) {
        if matches!(
            outcome,
            CaptureOutcome::Captured {
                readback: Some(_),
                ..
            }
        ) {
            self.0.push(BatchReadback {
                target,
                kind,
                outcome: outcome.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::{
        output::{Mode, Output, PhysicalProperties, Subpixel},
        utils::Transform,
    };
    use sweets_config::CaptureKind;

    use super::{BatchReadback, BatchReadbacks, CaptureOutcome, CaptureTarget};

    #[test]
    fn reuse_keeps_capture_privacy_and_pixel_coordinates_separate() {
        let output = Output::new(
            "batch".to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (100, 100).into(),
                refresh: 60_000,
            }),
            Some(Transform::Normal),
            None,
            None,
        );
        let target = CaptureTarget::full(&output, false).expect("test output has a mode");
        let batch = BatchReadbacks(vec![BatchReadback {
            target: target.clone(),
            kind: CaptureKind::OneShot,
            outcome: CaptureOutcome::NoDamage,
        }]);
        assert!(batch.get(&target, CaptureKind::OneShot).is_some());
        assert!(batch.get(&target, CaptureKind::Stream).is_none());
        let mut other = target.clone();
        other.include_cursor = true;
        assert!(batch.get(&other, CaptureKind::OneShot).is_none());
        other = target.clone();
        other.output_name = "neighbour".to_owned();
        assert!(batch.get(&other, CaptureKind::OneShot).is_none());
        other = target;
        other.region_location.x = 1;
        assert!(batch.get(&other, CaptureKind::OneShot).is_none());
    }
}
