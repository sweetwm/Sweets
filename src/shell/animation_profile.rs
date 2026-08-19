use crate::animation::{AnimationActivity, AnimationFamily, AnimationMember, AnimationOwner};

use super::{ShellState, motion::GeometryMotion};

impl ShellState {
    pub(crate) fn animation_profile_activity(&self) -> AnimationActivity {
        let mut members = Vec::new();
        for view in &self.views {
            if let Some(movement) = view.motion.as_ref().and_then(GeometryMotion::as_move) {
                members.push(AnimationMember {
                    family: AnimationFamily::Move,
                    owner: AnimationOwner::View(view.id().number()),
                    generation: movement.generation().get(),
                    output: movement.output_name().to_owned(),
                });
            }
            if let Some(resize) = view.motion.as_ref().and_then(GeometryMotion::as_resize) {
                members.push(AnimationMember {
                    family: AnimationFamily::Resize,
                    owner: AnimationOwner::View(view.id().number()),
                    generation: resize.generation().get(),
                    output: resize.output_name().to_owned(),
                });
            }
            if let Some(open) = &view.open_fade {
                members.push(AnimationMember {
                    family: AnimationFamily::Open,
                    owner: AnimationOwner::View(view.id().number()),
                    generation: open.generation().get(),
                    output: open.output_name().to_owned(),
                });
            }
        }
        members.extend(
            self.closing_presentations
                .iter()
                .map(|closing| AnimationMember {
                    family: AnimationFamily::Close,
                    owner: AnimationOwner::View(closing.view_id.number()),
                    generation: closing.fade.generation().get(),
                    output: closing.output_name.clone(),
                }),
        );
        members.extend(
            self.minimize_presentations
                .iter()
                .map(|presentation| AnimationMember {
                    family: AnimationFamily::Minimize,
                    owner: AnimationOwner::View(presentation.view_id.number()),
                    generation: presentation.fade.generation().get(),
                    output: presentation.output_name.clone(),
                }),
        );
        members.extend(self.workspace_transitions.iter().map(|transition| {
            let output = transition.output_name().to_owned();
            AnimationMember {
                family: AnimationFamily::Workspace,
                owner: AnimationOwner::Output(output.clone()),
                generation: transition.generation().get(),
                output,
            }
        }));
        if let (Some(generation), Some((output, _))) = (
            self.special_workspace_transition_generation(),
            self.special_workspace_transition_output(),
        ) {
            let output = output.to_owned();
            members.push(AnimationMember {
                family: AnimationFamily::SpecialWorkspace,
                owner: AnimationOwner::Output(output.clone()),
                generation: generation.get(),
                output,
            });
        }
        AnimationActivity { members }
    }
}
