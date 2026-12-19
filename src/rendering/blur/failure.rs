use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use smithay::{
    backend::renderer::{
        element::{Id, WeakId},
        gles::{GlesFrame, GlesRenderer},
        utils::CommitCounter,
    },
    utils::{Physical, Rectangle, Transform},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlurPass {
    Display,
    Capture,
    Snapshot,
}

#[derive(Clone, Copy, Debug)]
struct Attempt {
    pass: BlurPass,
    round: usize,
    failed: bool,
}

#[derive(Debug, Default)]
struct Failures {
    round: Cell<usize>,
    attempt: Cell<Option<Attempt>>,
    draws: RefCell<Vec<FailedDraw>>,
}

#[derive(Debug)]
struct FailedDraw {
    id: WeakId,
    output: String,
    pass: BlurPass,
    mode: sweets_config::BlurMode,
    commit: CommitCounter,
    dst: Rectangle<i32, Physical>,
    transform: Transform,
    round: usize,
}

pub(super) struct BlurDraw<'a> {
    pub(super) id: &'a Id,
    pub(super) output: &'a str,
    pub(super) mode: sweets_config::BlurMode,
    pub(super) commit: CommitCounter,
    pub(super) dst: Rectangle<i32, Physical>,
    pub(super) transform: Transform,
}

impl BlurDraw<'_> {
    fn same_effect(&self, failed: &FailedDraw, pass: BlurPass) -> bool {
        *self.id == failed.id
            && self.output == failed.output
            && pass == failed.pass
            && self.mode == failed.mode
    }

    pub(super) fn rejected(&self, frame: &GlesFrame<'_, '_>) -> bool {
        self.with_failures(frame, |state, attempt| {
            state.draws.borrow().iter().any(|failed| {
                self.same_effect(failed, attempt.pass)
                    && self.commit == failed.commit
                    && self.dst == failed.dst
                    && self.transform == failed.transform
            })
        })
        .unwrap_or(false)
    }

    pub(super) fn succeeded(&self, frame: &GlesFrame<'_, '_>) {
        self.with_failures(frame, |state, attempt| {
            state.draws.borrow_mut().retain(|failed| {
                failed.round == attempt.round
                    || !self.same_effect(failed, attempt.pass)
                    || self.commit == failed.commit
            });
        });
    }

    pub(super) fn fail(&self, frame: &GlesFrame<'_, '_>) {
        self.with_failures(frame, |state, mut attempt| {
            let mut draws = state.draws.borrow_mut();
            draws.retain(|failed| {
                failed.round == attempt.round || !self.same_effect(failed, attempt.pass)
            });
            draws.push(FailedDraw {
                id: self.id.downgrade(),
                output: self.output.to_owned(),
                pass: attempt.pass,
                mode: self.mode,
                commit: self.commit,
                dst: self.dst,
                transform: self.transform,
                round: attempt.round,
            });
            attempt.failed = true;
            state.attempt.set(Some(attempt));
        });
    }

    fn with_failures<T>(
        &self,
        frame: &GlesFrame<'_, '_>,
        apply: impl FnOnce(&Failures, Attempt) -> T,
    ) -> Option<T> {
        let failures = frame.egl_context().user_data().get::<Rc<Failures>>()?;
        Some(apply(failures, failures.attempt.get()?))
    }
}

pub(crate) fn render_with_blur_fallback<T, E>(
    renderer: &mut GlesRenderer,
    pass: BlurPass,
    mut render: impl FnMut(&mut GlesRenderer, bool) -> Result<T, E>,
) -> Result<T, E> {
    let failures = renderer
        .egl_context()
        .user_data()
        .get_or_insert(Rc::<Failures>::default)
        .clone();
    failures
        .draws
        .borrow_mut()
        .retain(|failed| failed.id.upgrade().is_some());
    let round = failures.round.get().wrapping_add(1);
    failures.round.set(round);
    let attempt = Attempt {
        pass,
        round,
        failed: false,
    };
    let previous = failures.attempt.replace(Some(attempt));
    let mut repaint = false;
    let result = loop {
        failures.attempt.set(Some(attempt));
        let result = render(renderer, repaint);
        if result.is_ok() || !failures.attempt.get().is_some_and(|attempt| attempt.failed) {
            break result;
        }
        // each failed draw is latched before retrying against a fully damaged target
        repaint = true;
    };
    failures.attempt.set(previous);
    result
}
