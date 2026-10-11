//! `wp_color_management_v1`: output and surface image descriptions
//!
//! The global stays hidden while no output renders HDR, so SDR sessions never
//! reach the conversion path; apps started before HDR was on need a restart.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::wp::color_management::v1::server::{
            wp_color_management_output_v1::WpColorManagementOutputV1,
            wp_color_manager_v1::WpColorManagerV1,
            wp_image_description_info_v1::WpImageDescriptionInfoV1,
        },
        wayland_server::{
            DisplayHandle, Resource, Weak,
            backend::{ClientId, GlobalId},
            protocol::wl_surface::WlSurface,
        },
    },
};
use tracing::{debug, info};

use crate::{
    backend::OutputHeadSnapshot,
    color::description::{ImageDescription, TargetVolume},
};

mod creator;
mod description;
mod dispatch;
mod feedback;
mod surface;

pub(crate) use description::DescriptionRecord;
pub(crate) use surface::committed_description;

const VERSION: u32 = 3;
const MAX_DESCRIPTIONS: usize = 256;
const MAX_CREATORS: usize = 16;
const MAX_OBJECTS: usize = 256;

/// live objects one client holds, each bounded
#[derive(Clone, Copy, Debug, Default)]
struct ClientCounts {
    descriptions: usize,
    creators: usize,
    outputs: usize,
    feedbacks: usize,
}

impl ClientCounts {
    fn is_empty(self) -> bool {
        self.descriptions == 0 && self.creators == 0 && self.outputs == 0 && self.feedbacks == 0
    }
}

#[derive(Clone, Copy, Debug)]
enum Counted {
    Description,
    Creator,
    Output,
    Feedback,
}

pub(crate) struct ColorManagementState {
    _global: GlobalId,
    visible: Arc<AtomicBool>,
    next_identity: u64,
    /// each output's current description; equal descriptions share one record
    outputs: Vec<(Output, Arc<DescriptionRecord>)>,
    output_objects: Vec<(String, Weak<WpColorManagementOutputV1>)>,
    feedback_surfaces: Vec<Weak<WlSurface>>,
    pending_information: Vec<(WpImageDescriptionInfoV1, Arc<DescriptionRecord>)>,
    clients: HashMap<ClientId, ClientCounts>,
}

impl ColorManagementState {
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        let visible = Arc::new(AtomicBool::new(false));
        Self {
            _global: display.create_global::<super::State, WpColorManagerV1, _>(
                VERSION,
                dispatch::GlobalData(visible.clone()),
            ),
            visible,
            next_identity: 1,
            outputs: Vec::new(),
            output_objects: Vec::new(),
            feedback_surfaces: Vec::new(),
            pending_information: Vec::new(),
            clients: HashMap::new(),
        }
    }

    /// identities are never reused, so a client can de-duplicate records by them
    fn record(
        &mut self,
        description: ImageDescription,
        built: &[(Output, Arc<DescriptionRecord>)],
    ) -> Arc<DescriptionRecord> {
        if let Some((_, record)) = built
            .iter()
            .chain(&self.outputs)
            .find(|(_, record)| record.description == description)
        {
            return record.clone();
        }
        self.client_record(description)
    }

    /// client descriptions always get a fresh identity
    fn client_record(&mut self, description: ImageDescription) -> Arc<DescriptionRecord> {
        let id = self.next_identity;
        self.next_identity += 1;
        Arc::new(DescriptionRecord { id, description })
    }

    fn output_record(&self, output: &Output) -> Option<&Arc<DescriptionRecord>> {
        self.outputs
            .iter()
            .find(|(candidate, _)| candidate == output)
            .map(|(_, record)| record)
    }

    fn output_record_by_name(&self, name: &str) -> Option<Arc<DescriptionRecord>> {
        self.outputs
            .iter()
            .find(|(output, _)| output.name() == name)
            .map(|(_, record)| record.clone())
    }

    /// `false` once the client is over its bound for `kind`, which is then not counted
    fn admit(&mut self, client: &ClientId, kind: Counted) -> bool {
        let counts = self.clients.entry(client.clone()).or_default();
        let (count, limit) = match kind {
            Counted::Description => (&mut counts.descriptions, MAX_DESCRIPTIONS),
            Counted::Creator => (&mut counts.creators, MAX_CREATORS),
            Counted::Output => (&mut counts.outputs, MAX_OBJECTS),
            Counted::Feedback => (&mut counts.feedbacks, MAX_OBJECTS),
        };
        if *count >= limit {
            debug!(
                ?kind,
                limit, "refused a colour-management object over its bound"
            );
            return false;
        }
        *count += 1;
        true
    }

    fn release(&mut self, client: &ClientId, kind: Counted) {
        let Some(counts) = self.clients.get_mut(client) else {
            return;
        };
        let count = match kind {
            Counted::Description => &mut counts.descriptions,
            Counted::Creator => &mut counts.creators,
            Counted::Output => &mut counts.outputs,
            Counted::Feedback => &mut counts.feedbacks,
        };
        *count = count.saturating_sub(1);
        if counts.is_empty() {
            self.clients.remove(client);
        }
    }
}

/// the description an output's head snapshot implies
fn output_description(snapshot: &OutputHeadSnapshot) -> ImageDescription {
    if snapshot.hdr {
        ImageDescription::hdr_output(
            snapshot.sdr_brightness.nits(),
            snapshot.color_volume.unwrap_or(TargetVolume::SYNTHETIC),
        )
    } else {
        ImageDescription::sdr_output()
    }
}

impl super::State {
    /// follows output colour after a hotplug, a reload or an HDR change
    pub(crate) fn sync_color_outputs(&mut self, snapshot: &[OutputHeadSnapshot]) {
        let live = self
            .outputs
            .iter()
            .map(|registered| registered.output.clone())
            .collect::<Vec<_>>();
        let mut outputs = Vec::new();
        let mut changed = Vec::new();
        for output in live {
            let name = output.name();
            let Some(head) = snapshot.iter().find(|head| head.name == name) else {
                continue;
            };
            let description = output_description(head);
            let record = self.color_management.record(description, &outputs);
            if self
                .color_management
                .output_record(&output)
                .is_none_or(|previous| previous.id != record.id)
            {
                changed.push(output.clone());
            }
            outputs.push((output, record));
        }
        let hdr = snapshot.iter().any(|head| head.hdr);
        if self.color_management.visible.swap(hdr, Ordering::AcqRel) != hdr {
            if hdr {
                info!("offering colour management to clients that start from now on");
            } else {
                info!("stopped offering colour management: no output renders HDR");
            }
        }
        self.color_management.outputs = outputs;
        if changed.is_empty() {
            return;
        }
        self.notify_output_descriptions(&changed);
        self.refresh_preferred_descriptions();
    }

    fn notify_output_descriptions(&mut self, changed: &[Output]) {
        self.color_management
            .output_objects
            .retain(|(_, object)| object.upgrade().is_ok());
        for (name, object) in &self.color_management.output_objects {
            let Some(output) = changed.iter().find(|output| output.name() == *name) else {
                continue;
            };
            let Ok(object) = object.upgrade() else {
                continue;
            };
            let Some(client) = object.client() else {
                continue;
            };
            object.image_description_changed();
            for wl_output in output.client_outputs(&client) {
                wl_output.done();
            }
        }
    }
}
