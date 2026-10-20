use crate::{capture::ScenePurpose, layout::LayoutRect, rendering::upload::UploadLatch};
use smithay::{
    backend::renderer::element::memory::MemoryRenderBuffer,
    utils::{Logical, Point, Rectangle},
};
use std::rc::Rc;

#[derive(Clone)]
pub(crate) struct SceneText {
    pub(crate) buffer: MemoryRenderBuffer,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) clip: Rectangle<i32, Logical>,
    pub(crate) alpha: f32,
    pub(crate) output_name: String,
    pub(crate) special: bool,
    pub(crate) upload: Rc<UploadLatch>,
    pub(crate) blocked: Vec<sweets_config::BlockOutFrom>,
}

impl SceneText {
    pub(in crate::shell) fn project(
        &mut self,
        anchor: LayoutRect,
        scale: f64,
        offset: (i32, i32),
        alpha: f32,
    ) {
        let rect = LayoutRect::new(self.clip.loc.into(), self.clip.size.into());
        if let Some(rect) =
            super::transition::motion::transform_layout_rect(rect, anchor, scale, offset)
        {
            self.clip = Rectangle::new(rect.location.into(), rect.size.into());
            self.location = self.clip.loc;
        } else {
            self.clip.size = (0, 0).into();
        }
        self.alpha *= alpha;
    }

    pub(crate) fn allowed(&self, purpose: ScenePurpose) -> bool {
        !self.blocked.iter().any(|rule| purpose.blocks(*rule))
    }
}
