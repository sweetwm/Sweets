use smithay::{
    reexports::wayland_server::{Client, Dispatch, DisplayHandle, GlobalDispatch, Resource},
    utils::Transform,
};
use tracing::warn;

use super::{
    ClientState, Configuration, ConfigurationHead, Head, HeadData, Manager, Mode, ModeData,
    OutputHeadSnapshot,
};

pub(in crate::protocol) fn finish_heads(client: &mut ClientState) {
    for (_, (head, modes)) in client.heads.drain() {
        for mode in modes {
            mode.finished();
        }
        head.finished();
    }
}

pub(in crate::protocol) fn send_head<D>(
    display: &DisplayHandle,
    client: &Client,
    client_state: &mut ClientState,
    output: &OutputHeadSnapshot,
    serial: u32,
) where
    D: GlobalDispatch<Manager, ()>
        + Dispatch<Manager, ()>
        + Dispatch<Head, HeadData>
        + Dispatch<Mode, ModeData>
        + Dispatch<Configuration, u32>
        + Dispatch<ConfigurationHead, super::ConfigurationHeadState>
        + 'static,
{
    let Ok(head) = client.create_resource::<Head, _, D>(
        display,
        client_state.manager.version(),
        HeadData {
            name: output.name.clone(),
            serial,
        },
    ) else {
        warn!(
            output = output.name,
            "failed to create output-management head"
        );
        return;
    };
    client_state.manager.head(&head);
    head.name(output.name.clone());
    head.description(output.description.clone());
    head.physical_size(output.physical_size_mm.0, output.physical_size_mm.1);
    if head.version() >= 2 {
        head.make(output.make.clone());
        head.model(output.model.clone());
        head.serial_number(output.serial_number.clone());
    }

    let mut modes = Vec::with_capacity(output.modes.len());
    for advertised in &output.modes {
        let Ok(mode) = client.create_resource::<Mode, _, D>(
            display,
            head.version(),
            ModeData {
                output: output.name.clone(),
                mode: *advertised,
            },
        ) else {
            warn!(
                output = output.name,
                "failed to create output-management mode"
            );
            continue;
        };
        head.mode(&mode);
        mode.size(advertised.size.0, advertised.size.1);
        mode.refresh(advertised.refresh_millihertz);
        if advertised.preferred {
            mode.preferred();
        }
        if output.enabled && advertised == &output.current_mode {
            head.current_mode(&mode);
        }
        modes.push(mode);
    }

    head.enabled(i32::from(output.enabled));
    if output.enabled {
        head.position(output.position.0, output.position.1);
        head.transform(to_smithay_transform(output.transform).into());
        head.scale(output.scale.as_f64());
    }
    if head.version() >= 4 {
        head.adaptive_sync(if output.adaptive_sync {
            smithay::reexports::wayland_protocols_wlr::output_management::v1::server::
                    zwlr_output_head_v1::AdaptiveSyncState::Enabled
        } else {
            smithay::reexports::wayland_protocols_wlr::output_management::v1::server::
                    zwlr_output_head_v1::AdaptiveSyncState::Disabled
        });
    }
    client_state
        .heads
        .insert(output.name.clone(), (head, modes));
}

fn to_smithay_transform(transform: sweets_config::MonitorTransform) -> Transform {
    match transform {
        sweets_config::MonitorTransform::Normal => Transform::Normal,
        sweets_config::MonitorTransform::Rotate90 => Transform::_90,
        sweets_config::MonitorTransform::Rotate180 => Transform::_180,
        sweets_config::MonitorTransform::Rotate270 => Transform::_270,
        sweets_config::MonitorTransform::Flipped => Transform::Flipped,
        sweets_config::MonitorTransform::Flipped90 => Transform::Flipped90,
        sweets_config::MonitorTransform::Flipped180 => Transform::Flipped180,
        sweets_config::MonitorTransform::Flipped270 => Transform::Flipped270,
    }
}
