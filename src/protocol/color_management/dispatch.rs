//! the manager global and per-output objects

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::wp::color_management::v1::server::{
            wp_color_management_output_v1::{self, WpColorManagementOutputV1},
            wp_color_manager_v1::{
                Error, Feature, Primaries, Request, TransferFunction, WpColorManagerV1,
            },
            wp_image_description_v1::Cause,
        },
        wayland_server::{Client, DataInit, DisplayHandle, New, Resource, backend::ClientId},
    },
    wayland::{Dispatch2, GlobalDispatch2},
};

use super::{super::State, Counted, creator::CreatorData, description::Delivery, feedback};
use crate::color::description::ImageDescription;

/// shared with the state, which shows the global only while an output renders HDR
#[derive(Debug)]
pub(super) struct GlobalData(pub(super) Arc<AtomicBool>);

#[derive(Debug)]
pub(super) struct ManagerData;

/// the named transfer functions a client of `version` may use
pub(super) fn offered_tf(version: u32) -> &'static [TransferFunction] {
    const COMMON: [TransferFunction; 4] = [
        TransferFunction::Gamma22,
        TransferFunction::Bt1886,
        TransferFunction::ExtLinear,
        TransferFunction::St2084Pq,
    ];
    const VERSION_1: [TransferFunction; 5] = [
        TransferFunction::Gamma22,
        TransferFunction::Bt1886,
        TransferFunction::ExtLinear,
        TransferFunction::St2084Pq,
        // deprecated from version 2, and decoded as gamma 2.2 here
        TransferFunction::Srgb,
    ];
    if version == 1 { &VERSION_1 } else { &COMMON }
}

pub(super) const OFFERED_PRIMARIES: [Primaries; 5] = [
    Primaries::Srgb,
    Primaries::Bt2020,
    Primaries::DisplayP3,
    Primaries::DciP3,
    Primaries::AdobeRgb,
];

impl GlobalDispatch2<WpColorManagerV1, State> for GlobalData {
    fn bind(
        &self,
        _state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<WpColorManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, ManagerData);
        manager.supported_intent(
            smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_color_manager_v1::RenderIntent::Perceptual,
        );
        let mut features = vec![
            Feature::Parametric,
            Feature::SetPrimaries,
            Feature::SetTfPower,
            Feature::SetLuminances,
            Feature::SetMasteringDisplayPrimaries,
            Feature::ExtendedTargetVolume,
            Feature::WindowsScrgb,
        ];
        // create_windows_bt2100 exists only from version 3
        if manager.version() >= 3 {
            features.push(Feature::WindowsBt2100);
        }
        for feature in features {
            manager.supported_feature(feature);
        }
        for tf in offered_tf(manager.version()) {
            manager.supported_tf_named(*tf);
        }
        for primaries in OFFERED_PRIMARIES {
            manager.supported_primaries_named(primaries);
        }
        manager.done();
    }

    fn can_view(&self, _client: &Client) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl Dispatch2<WpColorManagerV1, State> for ManagerData {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        manager: &WpColorManagerV1,
        request: Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        match request {
            Request::GetOutput { id, output } => {
                let admitted = state.color_management.admit(&client.id(), Counted::Output);
                let name = Output::from_resource(&output).map(|output| output.name());
                let object = data_init.init(
                    id,
                    OutputData {
                        name: name.clone(),
                        counted: admitted,
                    },
                );
                if let Some(name) = name.filter(|_| admitted) {
                    let objects = &mut state.color_management.output_objects;
                    objects.retain(|(_, object)| object.upgrade().is_ok());
                    objects.push((name, object.downgrade()));
                }
            }
            Request::GetSurface { id, surface } => {
                state.color_surface(client, manager, id, surface, data_init);
            }
            Request::GetSurfaceFeedback { id, surface } => {
                feedback::create(state, client, id, surface, data_init);
            }
            Request::CreateIccCreator { obj } => {
                data_init.init(obj, super::creator::IccData);
                manager.post_error(Error::UnsupportedFeature, "ICC profiles are not supported");
            }
            Request::CreateParametricCreator { obj } => {
                let admitted = state.color_management.admit(&client.id(), Counted::Creator);
                data_init.init(obj, CreatorData::new(admitted));
            }
            Request::CreateWindowsScrgb { image_description } => {
                let record = state
                    .color_management
                    .client_record(ImageDescription::windows_scrgb());
                state.deliver_description(
                    client,
                    data_init,
                    image_description,
                    Delivery::Ready {
                        record,
                        information: false,
                    },
                );
            }
            Request::CreateWindowsBt2100 { image_description } => {
                let record = state
                    .color_management
                    .client_record(ImageDescription::windows_bt2100());
                state.deliver_description(
                    client,
                    data_init,
                    image_description,
                    Delivery::Ready {
                        record,
                        information: false,
                    },
                );
            }
            // nothing here creates references, so no other protocol can have one
            Request::GetImageDescription {
                image_description, ..
            } => state.deliver_description(
                client,
                data_init,
                image_description,
                Delivery::Failed(Cause::Unsupported, "no image description references exist"),
            ),
            Request::Destroy => {}
            _ => {}
        }
    }
}

#[derive(Debug)]
pub(super) struct OutputData {
    /// `None` when the output was already gone, which makes the object inert
    name: Option<String>,
    counted: bool,
}

impl Dispatch2<WpColorManagementOutputV1, State> for OutputData {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        _resource: &WpColorManagementOutputV1,
        request: wp_color_management_output_v1::Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let wp_color_management_output_v1::Request::GetImageDescription { image_description } =
            request
        else {
            return;
        };
        if !self.counted {
            let delivery =
                Delivery::Failed(Cause::Unsupported, "too many colour-management outputs");
            state.deliver_description(client, data_init, image_description, delivery);
            return;
        }
        let delivery = self
            .name
            .as_deref()
            .and_then(|name| state.color_management.output_record_by_name(name))
            .map_or(
                Delivery::Failed(Cause::NoOutput, "the output no longer exists"),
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
        _resource: &WpColorManagementOutputV1,
    ) {
        if self.counted {
            state.color_management.release(&client, Counted::Output);
        }
    }
}
