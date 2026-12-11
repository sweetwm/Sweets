use super::state::WorkspaceTransition;
use crate::{
    animation::TransitionGeneration,
    desktop::{DesktopState, WorkspaceId},
    layout::LayoutRect,
};
use std::time::Duration;

use super::WorkspaceSwitchIntent;

fn intent(source: u8, target: u8) -> WorkspaceSwitchIntent {
    let animations = sweets_config::load_source(
        std::path::Path::new("/test/workspace.lua"),
        b"sweets.animations({ workspace_switch = { duration = 100, curve = { 0, 0, 1, 1 } } })",
    )
    .expect("valid animation config")
    .animations();
    WorkspaceSwitchIntent {
        source: WorkspaceId::from_number(source).expect("workspace"),
        target: WorkspaceId::from_number(target).expect("workspace"),
        output_name: "test".to_owned(),
        output_bounds: LayoutRect::new((0, 0), (100, 80)),
        spec: animations.workspace_switch().animation(),
        direction: sweets_config::WorkspaceAnimationDirection::Horizontal,
        step: None,
        progress: super::state::Progress::default(),
        preview: None,
        generation: None,
    }
}

#[test]
fn unsubmitted_workspace_sample_yields_to_the_current_frame() {
    let first = crate::desktop::ViewId::for_test(1);
    let second = crate::desktop::ViewId::for_test(2);
    let geometry = LayoutRect::new((0, 0), (100, 80));
    let mut slide = WorkspaceTransition::new(
        TransitionGeneration::FIRST,
        intent(1, 2),
        vec![(first, geometry, geometry)],
        vec![(second, geometry, geometry)],
        None,
    )
    .expect("visible switch");
    assert!(slide.prepare(Duration::ZERO));
    assert!(!slide.accept());
    assert!(slide.prepare(Duration::from_millis(50)));
    assert_eq!(slide.accepted_offset(second).map(|p| p.x), Some(100));
    assert!(slide.prepare(Duration::from_millis(150)));
    assert_eq!(
        slide.geometry(second, true).map(|value| value.0),
        Some(geometry)
    );
    assert!(slide.accept());
}

#[test]
fn switch_starts_exactly_and_reverse_retargets_from_accepted_pixels() {
    let mut desktop = DesktopState::default();
    let first = desktop.create_view(false).expect("first view id");
    let second = desktop.create_view(false).expect("second view id");
    let geometry = LayoutRect::new((0, 0), (100, 80));
    let mut forward = WorkspaceTransition::new(
        TransitionGeneration::FIRST,
        intent(1, 2),
        vec![(first, geometry, geometry)],
        vec![(second, geometry, geometry)],
        None,
    )
    .expect("visible switch");

    assert!(forward.prepare(Duration::ZERO));
    assert_eq!(
        forward.geometry(first, true).map(|value| value.0.location),
        Some((0, 0))
    );
    assert_eq!(
        forward.geometry(second, true).map(|value| value.0.location),
        Some((100, 0))
    );
    assert!(!forward.accept());
    assert!(forward.prepare(Duration::from_millis(50)));
    assert!(!forward.accept());
    assert_eq!(
        forward.accepted_offset(first).map(|point| point.x),
        Some(-50)
    );
    assert_eq!(
        forward.accepted_offset(second).map(|point| point.x),
        Some(50)
    );

    let (captured_outer, captured_content, ..) =
        forward.geometry(second, false).expect("accepted source");
    let mut reverse = WorkspaceTransition::new(
        TransitionGeneration::FIRST.next(),
        intent(2, 1),
        vec![(second, captured_outer, captured_content)],
        vec![(first, geometry, geometry)],
        Some(&forward),
    )
    .expect("reverse switch");
    assert!(reverse.prepare(Duration::from_millis(50)));
    assert_eq!(
        reverse.geometry(second, true).map(|value| value.0),
        Some(captured_outer)
    );
    assert_eq!(
        reverse.accepted_offset(second).map(|point| point.x),
        Some(50)
    );
    assert_eq!(
        reverse.accepted_offset(first).map(|point| point.x),
        Some(-50)
    );
    assert!(!reverse.accept());
    assert!(reverse.prepare(Duration::from_millis(150)));
    assert!(reverse.accept());
    assert_eq!(reverse.accepted_offset(first).map(|point| point.x), Some(0));
}
#[test]
fn driven_reversal_stalls_and_release_uses_only_accepted_pixels() {
    use super::state::Progress;
    let first = crate::desktop::ViewId::for_test(1);
    let second = crate::desktop::ViewId::for_test(2);
    let geometry = LayoutRect::new((0, 0), (100, 80));
    for commit in [false, true] {
        let mut driven_intent = intent(1, 2);
        driven_intent.progress = Progress::Driven(0.0);
        let mut driven = WorkspaceTransition::new(
            TransitionGeneration::FIRST,
            driven_intent,
            vec![(first, geometry, geometry)],
            vec![(second, geometry, geometry)],
            None,
        )
        .expect("preview");
        assert!(!driven.paces());
        for (millis, position, offset) in [(10, 0.7, -70), (20, 0.3, -30)] {
            assert!(driven.drive(position));
            assert!(driven.prepare(Duration::from_millis(millis)));
            assert!(!driven.accept());
            assert_eq!(driven.accepted_offset(first).map(|p| p.x), Some(offset));
            assert!(!driven.paces());
            assert!(!driven.prepare(Duration::from_secs(100)));
        }
        assert!(!driven.drive(f64::NAN));
        assert!(driven.drive(0.8));
        assert!(driven.prepare(Duration::from_millis(25)));
        assert!(driven.drive(0.3));
        assert!(!driven.prepare(Duration::from_millis(27)));
        assert!(!driven.paces());
        // this position has never reached the renderer and must not become
        // the origin of either release animation
        assert!(driven.drive(0.9));
        assert!(driven.prepare(Duration::from_millis(30)));
        let mut released = if commit {
            WorkspaceTransition::new(
                TransitionGeneration::FIRST.next(),
                intent(1, 2),
                vec![(first, geometry, geometry)],
                vec![(second, geometry, geometry)],
                Some(&driven),
            )
            .expect("clocked handoff")
        } else {
            driven.return_to_source();
            driven
        };
        assert!(released.prepare(Duration::from_millis(40)));
        assert_eq!(
            released.geometry(first, true).map(|v| v.0.location.0),
            Some(-30)
        );
        assert!(!released.accept());
        assert!(released.prepare(Duration::from_millis(140)));
        assert!(released.accept());
        assert_eq!(
            released.accepted_offset(first).map(|p| p.x),
            Some(if commit { -100 } else { 0 })
        );
        assert_eq!(
            released.accepted_offset(second).map(|p| p.x),
            Some(if commit { 0 } else { 100 })
        );
    }
}

#[test]
fn back_curves_keep_overshoot_clipping_and_accepted_reversal_origin() {
    use sweets_config::WorkspaceAnimationDirection::{Horizontal, Vertical};
    let first = crate::desktop::ViewId::for_test(1);
    let second = crate::desktop::ViewId::for_test(2);
    let geometry = LayoutRect::new((200, 100), (100, 80));
    for direction in [Horizontal, Vertical] {
        for (curve, backwards) in [
            ("0.34, 1.56, 0.64, 1", false),
            ("0.36, 0, 0.66, -0.56", true),
        ] {
            let config = format!(
                "sweets.animations({{ workspace_switch = {{ duration = 100, curve = {{ {curve} }} }} }})"
            );
            let mut specification = intent(1, 2);
            specification.spec = sweets_config::load_source(
                std::path::Path::new("/test/back.lua"),
                config.as_bytes(),
            )
            .expect("valid back curve")
            .animations()
            .workspace_switch()
            .animation();
            specification.direction = direction;
            specification.output_bounds = geometry;
            let mut forward = WorkspaceTransition::new(
                TransitionGeneration::FIRST,
                specification,
                vec![(first, geometry, geometry)],
                vec![(second, geometry, geometry)],
                None,
            )
            .expect("visible switch");
            assert!(forward.prepare(Duration::ZERO));
            assert!(!forward.accept());
            assert!(forward.prepare(Duration::from_millis(50)));
            // The prepared pose must not become the interruption origin until accepted.
            assert_eq!(forward.accepted_offset(first), Some((0, 0).into()));
            let (distance, extra) = if direction == Horizontal {
                (100, 9)
            } else {
                (80, 7)
            };
            let source = if backwards { extra } else { -distance - extra };
            let target = source + distance;
            let axis = |amount| {
                if direction == Horizontal {
                    (amount, 0)
                } else {
                    (0, amount)
                }
            };
            let visible = if backwards { first } else { second };
            let clip = forward.geometry(visible, true).expect("sliding frame").3;
            let expected_clip = if direction == Horizontal {
                LayoutRect::new(
                    (200 + if backwards { extra } else { 0 }, 100),
                    (100 - extra, 80),
                )
            } else {
                LayoutRect::new(
                    (200, 100 + if backwards { extra } else { 0 }),
                    (100, 80 - extra),
                )
            };
            assert_eq!(clip, expected_clip);
            assert!(!forward.accept(), "overshooting 100% is not completion");
            assert_eq!(forward.accepted_offset(first), Some(axis(source).into()));
            assert_eq!(forward.accepted_offset(second), Some(axis(target).into()));
            assert!(forward.prepare(Duration::from_millis(75)));
            let mut reverse_intent = intent(2, 1);
            reverse_intent.direction = direction;
            reverse_intent.output_bounds = geometry;
            let mut reverse = WorkspaceTransition::new(
                TransitionGeneration::FIRST.next(),
                reverse_intent,
                vec![(second, geometry, geometry)],
                vec![(first, geometry, geometry)],
                Some(&forward),
            )
            .expect("reverse from accepted overshoot");
            assert!(reverse.prepare(Duration::from_millis(75)));
            assert_eq!(reverse.accepted_offset(first), Some(axis(source).into()));
            assert_eq!(reverse.accepted_offset(second), Some(axis(target).into()));
            assert!(!reverse.accept());
            assert!(reverse.prepare(Duration::from_millis(175)));
            assert!(reverse.accept());
            assert_eq!(reverse.accepted_offset(first), Some((0, 0).into()));
            assert!(!forward.accept());
            assert!(forward.prepare(Duration::from_millis(100)));
            assert!(forward.accept());
            assert_eq!(forward.accepted_offset(first), Some(axis(-distance).into()));
            assert_eq!(forward.accepted_offset(second), Some((0, 0).into()));
        }
    }
}
