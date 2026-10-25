use std::time::Duration;

use super::RelayoutBatch;
use crate::{
    animation::TransitionGeneration,
    layout::LayoutRect,
    shell::{
        appearance::PresentedAppearance,
        transition::{
            motion::{GeometryMotion, MotionClock},
            movement::{MoveGeometry, WindowMovement},
            resize::{ResizeEnd, ResizeGeometry, WindowResize},
        },
    },
};

fn participant(output: &str, resize: bool) -> GeometryMotion {
    let source = LayoutRect::new((0, 0), (2000, 1000));
    let target = LayoutRect::new((1000, 0), (if resize { 1000 } else { 2000 }, 1000));
    if resize {
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(12),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let end = |rect| ResizeEnd {
            geometry: ResizeGeometry {
                outer: rect,
                content: rect,
            },
            visual: appearance.into(),
        };
        GeometryMotion::Resize(WindowResize::participant(
            TransitionGeneration::FIRST,
            output.to_owned(),
            end(source),
            end(target),
            None,
        ))
    } else {
        let geometry = |rect| MoveGeometry {
            outer: rect,
            content: rect,
        };
        GeometryMotion::Move(WindowMovement::participant(
            TransitionGeneration::FIRST,
            output.to_owned(),
            geometry(source),
            geometry(target),
        ))
    }
}

#[test]
fn mixed_refresh_relayout_advances_every_ready_frame_without_accepting_deferred_poses() {
    let config = sweets_config::load_source(
        std::path::Path::new("/test/pacing.lua"),
        b"sweets.animations({ enabled = true, window_move = { duration = 1000, curve = {0, 0, 1, 1} } })",
    ).expect("valid animation config");
    // Exercise both motion primitives at each refresh rate. The 60Hz output
    // also stalls for 150ms. Its first submission fails after preparation;
    // later redraws know it is deferred, as while awaiting a DRM page flip.
    for fast_resize in [false, true] {
        let mut batch = RelayoutBatch {
            source_order: Vec::new(),
            target_order: Vec::new(),
            members: Vec::new(),
            retained_background: Vec::new(),
            tab_sources: Vec::new(),
            clock: Some(MotionClock::new(
                TransitionGeneration::FIRST,
                config.animations().window_move(),
            )),
            pending: None,
        };
        let mut motions = [
            participant("144Hz", fast_resize),
            participant("60Hz", !fast_resize),
        ];
        let mut events = vec![(Duration::ZERO, 0), (Duration::ZERO, 1)];
        for (index, hz) in [(0, 144), (1, 60)] {
            events.extend(
                (1..=hz).map(|tick| (Duration::from_nanos(tick * 1_000_000_000 / hz), index)),
            );
        }
        events.sort_unstable();
        let mut previous_time = None;
        let mut accepted_frames = [0, 0];
        for (at, index) in events {
            if previous_time != Some(at) {
                if motions.iter().all(|motion| !motion.has_pending_sample()) {
                    batch.pending = None;
                }
                let sample = batch
                    .prepare_frame(at)
                    .expect("ready outputs must get a fresh sample");
                assert_eq!(sample.is_endpoint(), at == Duration::from_secs(1));
                previous_time = Some(at);
            }
            if index == 1 && at > Duration::from_millis(200) && at < Duration::from_millis(350) {
                continue;
            }
            let sample = batch.pending.as_ref().expect("prepared frame").sample;
            let before = motions[index].accepted_presentation();
            assert!(
                motions[index].prepare_shared(sample),
                "refresh only the ready output's sample"
            );
            assert_eq!(
                motions[index].accepted_presentation(),
                before,
                "sampling cannot accept geometry"
            );
            if index == 1 && at == Duration::from_millis(200) {
                continue;
            }
            let other_before = motions[1 - index].accepted_presentation();
            let pending = batch.pending.as_mut().expect("prepared frame");
            let clock = batch.clock.as_mut().expect("shared clock");
            let accepted = *pending
                .accepted
                .get_or_insert_with(|| clock.accept(pending.sample));
            let completed = motions[index].accept_shared(accepted);
            assert_eq!(
                motions[1 - index].accepted_presentation(),
                other_before,
                "another output stays unaccepted"
            );
            if !at.is_zero() {
                assert_ne!(
                    motions[index].accepted_presentation(),
                    before,
                    "{index} repeats geometry at {at:?}"
                );
                accepted_frames[index] += 1;
            }
            assert_eq!(
                completed,
                at == Duration::from_secs(1),
                "endpoint at its own submission"
            );
        }
        assert_eq!(accepted_frames, [144, 51]);
        for motion in &motions {
            assert_eq!(motion.accepted_presentation(), motion.target_presentation());
        }
    }
}
