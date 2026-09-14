use smithay::{
    backend::renderer::{
        damage::OutputDamageTracker,
        element::{Element, Id},
        utils::CommitCounter,
    },
    utils::{Buffer, Physical, Rectangle, Scale, Transform},
};

struct ProbeElement {
    id: Id,
    commit: CommitCounter,
    framebuffer_effect: bool,
    alpha: f32,
    geometry: Rectangle<i32, Physical>,
}

impl ProbeElement {
    fn new(framebuffer_effect: bool) -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            framebuffer_effect,
            alpha: 1.0,
            geometry: Rectangle::from_size((64, 64).into()),
        }
    }

    fn damage(&mut self) {
        self.commit.increment();
    }

    fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha;
    }

    fn set_geometry(&mut self, geometry: Rectangle<i32, Physical>) {
        self.geometry = geometry;
    }
}

impl Element for ProbeElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((64.0, 64.0).into())
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.framebuffer_effect
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }
}

#[test]
fn opacity_change_damages_the_complete_element_without_a_surface_commit() {
    let mut element = ProbeElement::new(false);
    let mut tracker = OutputDamageTracker::new((64, 64), 1.0, Transform::Normal);

    let (initial, _) = tracker
        .damage_output(1, std::slice::from_ref(&element))
        .expect("the static output mode is valid");
    assert_eq!(
        initial.expect("the first frame must be damaged").to_vec(),
        [Rectangle::from_size((64, 64).into())]
    );
    let (idle, _) = tracker
        .damage_output(1, std::slice::from_ref(&element))
        .expect("the static output mode is valid");
    assert!(idle.is_none());

    element.set_alpha(0.5);
    let (changed, _) = tracker
        .damage_output(1, std::slice::from_ref(&element))
        .expect("the static output mode is valid");
    assert_eq!(
        changed.expect("an alpha change must damage").to_vec(),
        [Rectangle::from_size((64, 64).into())]
    );

    let (stable, _) = tracker
        .damage_output(1, std::slice::from_ref(&element))
        .expect("the static output mode is valid");
    assert!(stable.is_none());

    // the same final-alpha path carries a committed alpha-modifier change.
    // returning to unit alpha must damage once as well, then become idle.
    element.set_alpha(1.0);
    let (restored, _) = tracker
        .damage_output(1, std::slice::from_ref(&element))
        .expect("the static output mode is valid");
    assert_eq!(
        restored.expect("restoring unit alpha must damage").to_vec(),
        [Rectangle::from_size((64, 64).into())]
    );
    let (restored_idle, _) = tracker
        .damage_output(1, std::slice::from_ref(&element))
        .expect("the static output mode is valid");
    assert!(restored_idle.is_none());
}

#[test]
fn framebuffer_effect_recaptures_for_initial_and_lower_damage_not_upper() {
    // smithay accepts elements in front-to-back order. This probe protects the
    // assumption that an effect observes damage behind it, but not damage from
    // an unrelated element above it.
    let mut elements = [
        ProbeElement::new(false),
        ProbeElement::new(true),
        ProbeElement::new(false),
    ];
    let effect_id = elements[1].id.clone();
    let mut tracker = OutputDamageTracker::new((64, 64), 1.0, Transform::Normal);

    let (initial_damage, initial_states) = tracker
        .damage_output(1, &elements)
        .expect("the static output mode is valid");
    assert!(initial_damage.is_some());
    assert!(
        initial_states
            .element_render_state(effect_id.clone())
            .is_some_and(|state| state.needs_capture)
    );

    let (idle_damage, idle_states) = tracker
        .damage_output(1, &elements)
        .expect("the static output mode is valid");
    assert!(idle_damage.is_none());
    assert!(
        idle_states
            .element_render_state(effect_id.clone())
            .is_some_and(|state| !state.needs_capture)
    );

    elements[0].damage();
    let (above_damage, above_states) = tracker
        .damage_output(1, &elements)
        .expect("the static output mode is valid");
    assert!(above_damage.is_some());
    assert!(
        above_states
            .element_render_state(effect_id.clone())
            .is_some_and(|state| !state.needs_capture)
    );

    elements[2].damage();
    let (lower_damage, lower_states) = tracker
        .damage_output(1, &elements)
        .expect("the static output mode is valid");
    assert!(lower_damage.is_some());
    assert!(
        lower_states
            .element_render_state(effect_id)
            .is_some_and(|state| state.needs_capture)
    );
}

#[test]
fn moving_an_expanded_effect_damages_its_old_and_new_capture_geometry() {
    let mut effect = ProbeElement::new(true);
    effect.set_geometry(Rectangle::new((0, 0).into(), (50, 64).into()));
    let mut tracker = OutputDamageTracker::new((128, 64), 1.0, Transform::Normal);

    tracker
        .damage_output(1, std::slice::from_ref(&effect))
        .expect("the static output mode is valid");
    let (idle, _) = tracker
        .damage_output(1, std::slice::from_ref(&effect))
        .expect("the static output mode is valid");
    assert!(idle.is_none());

    effect.set_geometry(Rectangle::new((78, 0).into(), (50, 64).into()));
    let (moved, _) = tracker
        .damage_output(1, std::slice::from_ref(&effect))
        .expect("the static output mode is valid");
    assert_eq!(
        moved.expect("moving the effect must damage").to_vec(),
        [
            Rectangle::new((0, 0).into(), (50, 64).into()),
            Rectangle::new((78, 0).into(), (50, 64).into()),
        ]
    );
}
