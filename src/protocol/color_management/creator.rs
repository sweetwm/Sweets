//! `wp_image_description_creator_params_v1`; the pure type does the validation

use std::sync::Mutex;

use smithay::{
    reexports::{
        wayland_protocols::wp::color_management::v1::server::{
            wp_color_manager_v1::{Primaries as ProtocolPrimaries, TransferFunction as ProtocolTf},
            wp_image_description_creator_icc_v1::{self, WpImageDescriptionCreatorIccV1},
            wp_image_description_creator_params_v1::{
                Error, Request, WpImageDescriptionCreatorParamsV1,
            },
            wp_image_description_v1::Cause,
        },
        wayland_server::{Client, DataInit, DisplayHandle, Resource, WEnum, backend::ClientId},
    },
    wayland::Dispatch2,
};

use super::{
    super::State,
    Counted,
    description::Delivery,
    dispatch::{OFFERED_PRIMARIES, offered_tf},
};
use crate::color::description::{
    DescriptionParams, NamedPrimaries, ParamsError, TransferFunction, primaries_from_protocol,
};

#[derive(Debug)]
pub(super) struct CreatorData {
    params: Mutex<DescriptionParams>,
    counted: bool,
}

impl CreatorData {
    pub(super) fn new(counted: bool) -> Self {
        Self {
            params: Mutex::new(DescriptionParams::default()),
            counted,
        }
    }
}

fn named_tf(tf: WEnum<ProtocolTf>, version: u32) -> Option<TransferFunction> {
    let WEnum::Value(tf) = tf else {
        return None;
    };
    if !offered_tf(version).contains(&tf) {
        return None;
    }
    match tf {
        ProtocolTf::Gamma22 => Some(TransferFunction::Gamma22),
        ProtocolTf::Srgb => Some(TransferFunction::Srgb),
        ProtocolTf::Bt1886 => Some(TransferFunction::Bt1886),
        ProtocolTf::ExtLinear => Some(TransferFunction::ExtLinear),
        ProtocolTf::St2084Pq => Some(TransferFunction::St2084Pq),
        _ => None,
    }
}

fn named_primaries(primaries: WEnum<ProtocolPrimaries>) -> Option<NamedPrimaries> {
    let WEnum::Value(primaries) = primaries else {
        return None;
    };
    if !OFFERED_PRIMARIES.contains(&primaries) {
        return None;
    }
    match primaries {
        ProtocolPrimaries::Srgb => Some(NamedPrimaries::Srgb),
        ProtocolPrimaries::Bt2020 => Some(NamedPrimaries::Bt2020),
        ProtocolPrimaries::DisplayP3 => Some(NamedPrimaries::DisplayP3),
        ProtocolPrimaries::DciP3 => Some(NamedPrimaries::DciP3),
        ProtocolPrimaries::AdobeRgb => Some(NamedPrimaries::AdobeRgb),
        _ => None,
    }
}

fn post(creator: &WpImageDescriptionCreatorParamsV1, error: ParamsError) {
    let (code, message) = match error {
        ParamsError::IncompleteSet => (
            Error::IncompleteSet,
            "transfer function and primaries are required",
        ),
        ParamsError::AlreadySet => (Error::AlreadySet, "property already set"),
        ParamsError::InvalidTf => (Error::InvalidTf, "transfer function is not supported"),
        ParamsError::InvalidLuminance => {
            (Error::InvalidLuminance, "invalid luminance value or range")
        }
    };
    creator.post_error(code, message);
}

impl Dispatch2<WpImageDescriptionCreatorParamsV1, State> for CreatorData {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        creator: &WpImageDescriptionCreatorParamsV1,
        request: Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let version = creator.version();
        let mut params = self
            .params
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = match request {
            Request::SetTfNamed { tf } => match named_tf(tf, version) {
                Some(tf) => params.set_tf(tf),
                None => Err(ParamsError::InvalidTf),
            },
            Request::SetTfPower { eexp } => params.set_tf(TransferFunction::Power(eexp)),
            Request::SetPrimariesNamed { primaries } => match named_primaries(primaries) {
                Some(named) => params.set_primaries(named.primaries(), Some(named)),
                None => {
                    creator.post_error(Error::InvalidPrimariesNamed, "primaries are not supported");
                    return;
                }
            },
            Request::SetPrimaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => params.set_primaries(
                primaries_from_protocol([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]),
                None,
            ),
            Request::SetLuminances {
                min_lum,
                max_lum,
                reference_lum,
            } => params.set_luminances(min_lum, max_lum, reference_lum),
            Request::SetMasteringDisplayPrimaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => params.set_mastering_primaries(primaries_from_protocol([
                r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y,
            ])),
            Request::SetMasteringLuminance { min_lum, max_lum } => {
                params.set_mastering_luminance(min_lum, max_lum)
            }
            Request::SetMaxCll { max_cll } => params.set_max_cll(max_cll),
            Request::SetMaxFall { max_fall } => params.set_max_fall(max_fall),
            Request::Create { image_description } if !self.counted => {
                drop(params);
                let delivery =
                    Delivery::Failed(Cause::Unsupported, "too many image description creators");
                state.deliver_description(client, data_init, image_description, delivery);
                return;
            }
            Request::Create { image_description } => {
                let delivery = match std::mem::take(&mut *params).create(version) {
                    Err(error) => {
                        post(creator, error);
                        return;
                    }
                    Ok(Err(message)) => {
                        tracing::debug!(message, "refused a parametric image description");
                        Delivery::Failed(Cause::Unsupported, message)
                    }
                    Ok(Ok(description)) => Delivery::Ready {
                        record: state.color_management.client_record(description),
                        information: false,
                    },
                };
                drop(params);
                state.deliver_description(client, data_init, image_description, delivery);
                return;
            }
            _ => return,
        };
        if let Err(error) = result {
            post(creator, error);
        }
    }

    fn destroyed(
        &self,
        state: &mut State,
        client: ClientId,
        _resource: &WpImageDescriptionCreatorParamsV1,
    ) {
        if self.counted {
            state.color_management.release(&client, Counted::Creator);
        }
    }
}

/// exists only long enough for the `unsupported_feature` error
#[derive(Debug)]
pub(super) struct IccData;

impl Dispatch2<WpImageDescriptionCreatorIccV1, State> for IccData {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _resource: &WpImageDescriptionCreatorIccV1,
        _request: wp_image_description_creator_icc_v1::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
    }
}
