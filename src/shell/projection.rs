use crate::{desktop::overview::TileProjection, shell::SceneElement};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ProjectionRole {
    Workspace,
    Preview {
        purpose: crate::capture::ScenePurpose,
        background: smithay::backend::renderer::element::Id,
        blocked: bool,
    },
}

impl ProjectionRole {
    pub(crate) fn is_preview(&self) -> bool {
        matches!(self, Self::Preview { .. })
    }
}

#[derive(Clone)]
pub(crate) struct SceneProjectedRun {
    pub(crate) role: ProjectionRole,
    pub(crate) output_name: String,
    pub(crate) projection: TileProjection,
    pub(crate) elements: Vec<SceneElement>,
}
