use std::time::Duration;

use smithay::{
    reexports::{
        wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::{
            Flags, ZwlrScreencopyFrameV1,
        },
        wayland_server::Resource,
    },
    utils::{Buffer, Rectangle},
};

pub(in crate::protocol::capture) struct WlrCompletion {
    pub(in crate::protocol) frame: ZwlrScreencopyFrameV1,
    pub(in crate::protocol) with_damage: bool,
    pub(in crate::protocol) completed: bool,
}

impl WlrCompletion {
    pub(in crate::protocol::capture) fn frame(&self) -> &ZwlrScreencopyFrameV1 {
        &self.frame
    }

    pub(in crate::protocol::capture) fn success(
        mut self,
        damage: Option<Vec<Rectangle<i32, Buffer>>>,
        presented: Duration,
    ) {
        if !self.frame.is_alive() {
            self.completed = true;
            return;
        }
        if self.with_damage {
            for damage in damage.into_iter().flatten() {
                self.frame.damage(
                    damage.loc.x as u32,
                    damage.loc.y as u32,
                    damage.size.w as u32,
                    damage.size.h as u32,
                );
            }
        }
        self.frame.flags(Flags::empty());
        self.frame.ready(
            (presented.as_secs() >> 32) as u32,
            presented.as_secs() as u32,
            presented.subsec_nanos(),
        );
        self.completed = true;
    }

    pub(in crate::protocol::capture) fn fail(mut self) {
        if self.frame.is_alive() {
            self.frame.failed();
        }
        self.completed = true;
    }
}

impl Drop for WlrCompletion {
    fn drop(&mut self) {
        if !self.completed && self.frame.is_alive() {
            self.frame.failed();
        }
    }
}
