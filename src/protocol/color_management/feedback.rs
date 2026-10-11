//! preferred descriptions: a surface prefers the description of the output it
//! is assigned to, the one its preferred scale comes from; before it maps it
//! takes the selected output's, and once hidden it keeps the last one

use std::sync::{Arc, Mutex};

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::wp::color_management::v1::server::wp_color_management_surface_feedback_v1::{
            Error, Request, WpColorManagementSurfaceFeedbackV1,
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, Weak, backend::ClientId,
            protocol::wl_surface::WlSurface,
        },
    },
    wayland::{
        Dispatch2,
        compositor::{TraversalAction, with_states, with_surface_tree_downward},
    },
};

use super::{
    super::State,
    ColorManagementState, Counted,
    description::{Delivery, DescriptionRecord},
};

#[derive(Debug, Default)]
struct Feedback {
    objects: Vec<WpColorManagementSurfaceFeedbackV1>,
    preferred: Option<Arc<DescriptionRecord>>,
}

/// one surface's feedback objects and what they were last told
#[derive(Debug, Default)]
struct SurfaceFeedback(Mutex<Feedback>);

impl SurfaceFeedback {
    fn lock(&self) -> std::sync::MutexGuard<'_, Feedback> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn announce(object: &WpColorManagementSurfaceFeedbackV1, record: &DescriptionRecord) {
    if object.version() >= 2 {
        object.preferred_changed2((record.id >> 32) as u32, record.id as u32);
    } else {
        object.preferred_changed((record.id as u32).max(1));
    }
}

impl Feedback {
    /// sends nothing when the identity is unchanged
    fn prefer(&mut self, record: &Arc<DescriptionRecord>) {
        if self
            .preferred
            .as_ref()
            .is_some_and(|current| current.id == record.id)
        {
            return;
        }
        for object in &self.objects {
            announce(object, record);
        }
        self.preferred = Some(record.clone());
    }
}

impl ColorManagementState {
    /// call when the surface tree's assigned output changed
    pub(in crate::protocol) fn follow_output(&self, root: &WlSurface, output: &Output) {
        let Some(record) = self.output_record(output) else {
            return;
        };
        with_surface_tree_downward(
            root,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |_, states, ()| {
                if let Some(feedback) = states.data_map.get::<SurfaceFeedback>() {
                    feedback.lock().prefer(record);
                }
            },
            |_, _, ()| true,
        );
    }
}

impl State {
    /// walks surface trees, so never call it while holding a surface's state
    fn preferred_record(&self, surface: &WlSurface) -> Option<Arc<DescriptionRecord>> {
        let color = &self.color_management;
        self.output_for_surface(surface)
            .and_then(|output| color.output_record(&output).cloned())
            .or_else(|| {
                self.selected_output_name()
                    .and_then(|name| color.output_record_by_name(name))
            })
            .or_else(|| color.outputs.first().map(|(_, record)| record.clone()))
    }

    /// re-announces after an output description changed
    pub(super) fn refresh_preferred_descriptions(&mut self) {
        let surfaces = std::mem::take(&mut self.color_management.feedback_surfaces)
            .into_iter()
            .filter_map(|surface| surface.upgrade().ok())
            .collect::<Vec<_>>();
        for surface in &surfaces {
            let Some(record) = self.preferred_record(surface) else {
                continue;
            };
            with_states(surface, |states| {
                if let Some(feedback) = states.data_map.get::<SurfaceFeedback>() {
                    feedback.lock().prefer(&record);
                }
            });
        }
        self.color_management.feedback_surfaces =
            surfaces.iter().map(Resource::downgrade).collect();
    }
}

pub(super) fn create(
    state: &mut State,
    client: &Client,
    id: New<WpColorManagementSurfaceFeedbackV1>,
    surface: WlSurface,
    data_init: &mut DataInit<'_, State>,
) {
    let admitted = state
        .color_management
        .admit(&client.id(), Counted::Feedback);
    let object = data_init.init(
        id,
        FeedbackData {
            surface: Mutex::new(surface.downgrade()),
            counted: admitted,
        },
    );
    // over its bound the object stays out of every list and only answers "failed"
    if !admitted {
        return;
    }
    let preferred = state.preferred_record(&surface);
    let first = with_states(&surface, |states| {
        let first = states.data_map.get::<SurfaceFeedback>().is_none();
        let feedback = states
            .data_map
            .get_or_insert_threadsafe(SurfaceFeedback::default);
        let mut feedback = feedback.lock();
        if feedback.preferred.is_none() {
            feedback.preferred = preferred;
        }
        // a client learns the current identity without asking first
        if let Some(record) = &feedback.preferred {
            announce(&object, record);
        }
        feedback.objects.push(object);
        first
    });
    if first {
        let surfaces = &mut state.color_management.feedback_surfaces;
        surfaces.retain(|surface| surface.upgrade().is_ok());
        surfaces.push(surface.downgrade());
    }
}

#[derive(Debug)]
pub(super) struct FeedbackData {
    surface: Mutex<Weak<WlSurface>>,
    counted: bool,
}

impl FeedbackData {
    fn surface(&self) -> Option<WlSurface> {
        self.surface
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade()
            .ok()
    }
}

impl Dispatch2<WpColorManagementSurfaceFeedbackV1, State> for FeedbackData {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        resource: &WpColorManagementSurfaceFeedbackV1,
        request: Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let image_description = match request {
            Request::GetPreferred { image_description }
            | Request::GetPreferredParametric { image_description } => image_description,
            _ => return,
        };
        let Some(surface) = self.surface() else {
            resource.post_error(Error::Inert, "wl_surface was destroyed");
            return;
        };
        if !self.counted {
            let delivery = Delivery::Failed(
                smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_v1::Cause::Unsupported,
                "too many colour-management feedback objects",
            );
            state.deliver_description(client, data_init, image_description, delivery);
            return;
        }
        let preferred = with_states(&surface, |states| {
            states
                .data_map
                .get::<SurfaceFeedback>()
                .and_then(|feedback| feedback.lock().preferred.clone())
        })
        .or_else(|| state.preferred_record(&surface));
        let delivery = preferred.map_or(
            Delivery::Failed(
                smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_v1::Cause::NoOutput,
                "no output is available",
            ),
            |record| Delivery::Ready {
                record,
                information: true,
            },
        );
        state.deliver_description(client, data_init, image_description, delivery);
    }

    fn destroyed(
        &self,
        state: &mut State,
        client: ClientId,
        resource: &WpColorManagementSurfaceFeedbackV1,
    ) {
        if self.counted {
            state.color_management.release(&client, Counted::Feedback);
        }
        if let Some(surface) = self.surface() {
            with_states(&surface, |states| {
                if let Some(feedback) = states.data_map.get::<SurfaceFeedback>() {
                    feedback.lock().objects.retain(|object| object != resource);
                }
            });
        }
    }
}
