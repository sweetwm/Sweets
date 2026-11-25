use crate::{
    desktop::{GroupId, ViewId},
    notify::SwitcherIcon,
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TabRasterId {
    pub(crate) group: GroupId,
    pub(crate) member: ViewId,
    pub(crate) output: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabTitle {
    pub(crate) text: String,
    pub(crate) font: String,
    pub(crate) color: sweets_config::Rgba,
    pub(crate) align: sweets_config::TabAlign,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabRasterKey {
    pub(crate) title: Option<TabTitle>,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) scale: i32,
    pub(crate) output_scale: u64,
    pub(crate) icon_revision: Option<u64>,
    pub(crate) theme: Option<String>,
    pub(crate) theme_revision: u64,
    pub(crate) lookup: Option<crate::notify::IconLookup>,
}

impl TabRasterKey {
    pub(super) fn icon_edge(&self) -> i32 {
        let padded = self.height - 8;
        if self.title.is_some() {
            padded.clamp(0, 32)
        } else {
            padded.max(self.height / 2).clamp(1, 32).min(self.width)
        }
    }
}

#[derive(Clone)]
pub(crate) struct TabRasterRequest {
    pub(crate) id: TabRasterId,
    pub(crate) key: TabRasterKey,
    pub(crate) icon: Option<SwitcherIcon>,
}

pub(crate) struct TabsRequest {
    pub(crate) revision: u64,
    pub(crate) labels: Vec<TabRasterRequest>,
}

pub(crate) struct TabRasterResult {
    pub(crate) id: TabRasterId,
    pub(crate) key: TabRasterKey,
    pub(crate) pixels: Option<Vec<u8>>,
}

pub(crate) struct TabsResult {
    pub(crate) revision: u64,
    pub(crate) labels: Vec<TabRasterResult>,
}
