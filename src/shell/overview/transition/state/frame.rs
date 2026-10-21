use super::*;

impl OverviewTransition {
    pub(in crate::shell) fn prepare(&mut self, name: &str, at: Duration) -> bool {
        let Some(output) = self.outputs.iter_mut().find(|output| output.name == name) else {
            return false;
        };
        if output.complete
            || output.accepted_at.is_some_and(|accepted| at <= accepted)
            || output
                .pending
                .is_some_and(|pending| at <= pending.frame.sampled_at())
        {
            return false;
        }
        let (progress, endpoint) = if output.immediate {
            (1.0, true)
        } else {
            self.clock.sample(at)
        };
        let sample = if endpoint || progress >= 1.0 {
            output.to
        } else {
            CameraSample {
                camera: output.from.camera.interpolate(output.to.camera, progress),
                progress: output.from.progress
                    + (output.to.progress - output.from.progress) * progress,
            }
        };
        if self.clock.driven().is_some()
            && output.accepted_at.is_some()
            && output.pending.is_none()
            && output.accepted == sample
        {
            return false;
        }
        output.pending = Some(Pending {
            frame: AnimationFrameSample::new(self.generation, at),
            sample,
            endpoint,
        });
        for effect in &mut output.effects {
            effect.pending = Some(if endpoint {
                effect.to
            } else {
                effect.from + (effect.to - effect.from) * progress as f32
            });
        }
        true
    }

    pub(in crate::shell) fn accept(&mut self, name: &str) -> bool {
        let Some(output) = self.outputs.iter_mut().find(|output| output.name == name) else {
            return false;
        };
        let Some(pending) = output.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        output.accepted = pending.sample;
        output.accepted_at = Some(pending.frame.sampled_at());
        output.complete = pending.endpoint;
        for effect in &mut output.effects {
            if let Some(value) = effect.pending.take() {
                effect.accepted = value;
            }
        }
        self.clock.accept(pending.frame.sampled_at(), self.spec);
        if self.probe {
            tracing::debug!(
                generation = self.generation.get(),
                output = name,
                progress = output.accepted.progress,
                endpoint = pending.endpoint,
                "accepted overview camera"
            );
        }
        true
    }

    pub(in crate::shell) fn paces(&self, name: &str) -> bool {
        self.output(name).is_some_and(|output| {
            output.pending.is_some()
                || self.clock.driven().map_or(!output.complete, |position| {
                    output.accepted.progress
                        != output.from.progress
                            + (output.to.progress - output.from.progress) * position
                })
        })
    }

    pub(in crate::shell) fn owns_output(&self, name: &str) -> bool {
        self.output(name).is_some()
    }

    pub(in crate::shell::overview::transition) fn driven_generation(
        &self,
    ) -> Option<TransitionGeneration> {
        self.clock.driven().map(|_| self.generation)
    }

    pub(in crate::shell::overview::transition) fn drive(&mut self, position: f64) -> bool {
        self.clock.drive(position)
    }

    pub(in crate::shell) fn viewport_is_timed(&self) -> bool {
        self.motion.is_viewport() && !matches!(self.clock, super::super::clock::Clock::Immediate)
    }

    pub(in crate::shell) fn completed(&self) -> bool {
        self.outputs.iter().all(|output| output.complete)
    }
}

impl OutputCamera {
    pub(super) fn sample(&self, scene: bool) -> CameraSample {
        if scene {
            self.pending.map_or(self.accepted, |pending| pending.sample)
        } else {
            self.accepted
        }
    }
}
