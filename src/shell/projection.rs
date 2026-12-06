use crate::{desktop::overview::TileProjection, shell::SceneElement};
use smithay::utils::{Logical, Rectangle};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ProjectionRole {
    Workspace,
    OverviewDrag {
        bounds: Rectangle<i32, Logical>,
    },
    Preview {
        purpose: crate::capture::ScenePurpose,
        background: smithay::backend::renderer::element::Id,
        blocked: bool,
    },
}

impl ProjectionRole {
    pub(crate) fn is_overview_drag(&self) -> bool {
        matches!(self, Self::OverviewDrag { .. })
    }

    pub(crate) fn is_preview(&self) -> bool {
        matches!(self, Self::Preview { .. })
    }
}

impl SceneProjectedRun {
    pub(crate) fn visible_on_output(
        &self,
        output: &str,
        geometry: Rectangle<i32, Logical>,
    ) -> bool {
        match self.role {
            ProjectionRole::OverviewDrag { bounds } => bounds.overlaps(geometry),
            _ => self.output_name == output,
        }
    }
}

#[derive(Clone)]
pub(crate) struct SceneProjectedRun {
    pub(crate) role: ProjectionRole,
    pub(crate) output_name: String,
    pub(crate) projection: TileProjection,
    pub(crate) elements: Vec<SceneElement>,
}
