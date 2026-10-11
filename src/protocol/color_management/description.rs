//! image description records, their protocol objects and info events

use std::sync::Arc;

use smithay::{
    reexports::{
        wayland_protocols::wp::color_management::v1::server::{
            wp_color_manager_v1::{Primaries as ProtocolPrimaries, TransferFunction as ProtocolTf},
            wp_image_description_info_v1::WpImageDescriptionInfoV1,
            wp_image_description_v1::{Cause, Error, Request, WpImageDescriptionV1},
        },
        wayland_server::{Client, DataInit, DisplayHandle, New, Resource, backend::ClientId},
    },
    wayland::Dispatch2,
};

use super::{super::State, Counted};
use crate::color::{
    Primaries,
    description::{ImageDescription, NamedPrimaries, TransferFunction},
};

/// one immutable description and its identity
#[derive(Debug)]
pub(crate) struct DescriptionRecord {
    pub(crate) id: u64,
    pub(crate) description: ImageDescription,
}

#[derive(Debug)]
pub(super) enum DescriptionObject {
    /// `information` says whether `get_information` is allowed
    Ready {
        record: Arc<DescriptionRecord>,
        information: bool,
    },
    Failed,
}

#[derive(Debug)]
pub(super) struct DescriptionData {
    pub(super) object: DescriptionObject,
    counted: bool,
}

impl DescriptionData {
    pub(super) fn ready_record(&self) -> Option<&Arc<DescriptionRecord>> {
        match &self.object {
            DescriptionObject::Ready { record, .. } => Some(record),
            DescriptionObject::Failed => None,
        }
    }
}

/// the outcome a creating request gives a new description object
pub(super) enum Delivery {
    Ready {
        record: Arc<DescriptionRecord>,
        information: bool,
    },
    Failed(Cause, &'static str),
}

impl State {
    /// initializes the object and sends `ready` or `failed` at once, as every
    /// creating request here allows
    pub(super) fn deliver_description(
        &mut self,
        client: &Client,
        data_init: &mut DataInit<'_, State>,
        id: New<WpImageDescriptionV1>,
        delivery: Delivery,
    ) {
        let delivery = match delivery {
            Delivery::Ready { .. }
                if !self
                    .color_management
                    .admit(&client.id(), Counted::Description) =>
            {
                Delivery::Failed(Cause::Unsupported, "too many image descriptions")
            }
            delivery => delivery,
        };
        let (object, counted) = match &delivery {
            Delivery::Ready {
                record,
                information,
            } => (
                DescriptionObject::Ready {
                    record: record.clone(),
                    information: *information,
                },
                true,
            ),
            Delivery::Failed(..) => (DescriptionObject::Failed, false),
        };
        let resource = data_init.init(id, DescriptionData { object, counted });
        match delivery {
            Delivery::Ready { record, .. } if resource.version() >= 2 => {
                resource.ready2((record.id >> 32) as u32, record.id as u32);
            }
            // ponytail: the low 32 bits only collide after 4 billion records
            Delivery::Ready { record, .. } => resource.ready((record.id as u32).max(1)),
            Delivery::Failed(cause, message) => resource.failed(cause, message.to_owned()),
        }
    }
}

impl State {
    /// call after client dispatch
    pub(crate) fn send_pending_color_information(&mut self) {
        for (info, record) in std::mem::take(&mut self.color_management.pending_information) {
            if info.is_alive() {
                send_information(&info, &record.description);
            }
        }
    }
}

impl Dispatch2<WpImageDescriptionV1, State> for DescriptionData {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        resource: &WpImageDescriptionV1,
        request: Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let Request::GetInformation { information } = request else {
            return;
        };
        match &self.object {
            DescriptionObject::Failed => {
                resource.post_error(Error::NotReady, "image description is not ready");
            }
            DescriptionObject::Ready {
                information: false, ..
            } => resource.post_error(
                Error::NoInformation,
                "this image description does not allow get_information",
            ),
            DescriptionObject::Ready { record, .. } => {
                // "done" destroys the object, which libwayland must not see before
                // this request has finished creating it
                let info = data_init.init(information, InfoData);
                state
                    .color_management
                    .pending_information
                    .push((info, record.clone()));
            }
        }
    }

    fn destroyed(&self, state: &mut State, client: ClientId, _resource: &WpImageDescriptionV1) {
        if self.counted {
            state
                .color_management
                .release(&client, Counted::Description);
        }
    }
}

#[derive(Debug)]
pub(super) struct InfoData;

impl Dispatch2<WpImageDescriptionInfoV1, State> for InfoData {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _resource: &WpImageDescriptionInfoV1,
        _request: smithay::reexports::wayland_protocols::wp::color_management::v1::server::wp_image_description_info_v1::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
    }
}

fn chromaticities(primaries: Primaries) -> [i32; 8] {
    let scaled = |value: f64| (value * 1e6).round() as i32;
    let [red, green, blue, white] = [
        primaries.red,
        primaries.green,
        primaries.blue,
        primaries.white,
    ];
    [
        scaled(red[0]),
        scaled(red[1]),
        scaled(green[0]),
        scaled(green[1]),
        scaled(blue[0]),
        scaled(blue[1]),
        scaled(white[0]),
        scaled(white[1]),
    ]
}

/// every event the info interface requires for a parametric description, then `done`
fn send_information(info: &WpImageDescriptionInfoV1, description: &ImageDescription) {
    let [rx, ry, gx, gy, bx, by, wx, wy] = chromaticities(description.primaries);
    info.primaries(rx, ry, gx, gy, bx, by, wx, wy);
    if let Some(named) = description.primaries_named {
        info.primaries_named(protocol_primaries(named));
    }
    match description.tf {
        TransferFunction::Power(eexp) => info.tf_power(eexp),
        tf => info.tf_named(protocol_tf(tf)),
    }
    let luminances = description.luminances;
    let scaled_min = |min: f64| (min * 10000.0).round() as u32;
    info.luminances(
        scaled_min(luminances.min),
        luminances.max.round() as u32,
        luminances.reference.round() as u32,
    );
    let [rx, ry, gx, gy, bx, by, wx, wy] = chromaticities(description.target_primaries);
    info.target_primaries(rx, ry, gx, gy, bx, by, wx, wy);
    let (min, max) = description.target_luminance;
    info.target_luminance(scaled_min(min), max.round() as u32);
    if let Some(cll) = description.max_cll {
        info.target_max_cll(cll.round() as u32);
    }
    if let Some(fall) = description.max_fall {
        info.target_max_fall(fall.round() as u32);
    }
    info.done();
}

pub(super) fn protocol_primaries(named: NamedPrimaries) -> ProtocolPrimaries {
    match named {
        NamedPrimaries::Srgb => ProtocolPrimaries::Srgb,
        NamedPrimaries::Bt2020 => ProtocolPrimaries::Bt2020,
        NamedPrimaries::DisplayP3 => ProtocolPrimaries::DisplayP3,
        NamedPrimaries::DciP3 => ProtocolPrimaries::DciP3,
        NamedPrimaries::AdobeRgb => ProtocolPrimaries::AdobeRgb,
    }
}

pub(super) fn protocol_tf(tf: TransferFunction) -> ProtocolTf {
    match tf {
        TransferFunction::Gamma22 | TransferFunction::Power(_) => ProtocolTf::Gamma22,
        TransferFunction::Srgb => ProtocolTf::Srgb,
        TransferFunction::Bt1886 => ProtocolTf::Bt1886,
        TransferFunction::ExtLinear => ProtocolTf::ExtLinear,
        TransferFunction::St2084Pq => ProtocolTf::St2084Pq,
    }
}
