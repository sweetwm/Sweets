use tracing::warn;

use super::State;
use crate::shell::remembered_geometry::{self, GeometryWriter, RememberedGeometry};

impl State {
    /// loads the state file before the event loop runs and starts its writer
    pub(super) fn start_remembered_geometry(&mut self) -> Option<GeometryWriter> {
        let Some(path) = remembered_geometry::state_path() else {
            warn!("no state directory; remembered window geometry lasts only this session");
            return None;
        };
        self.replace_remembered_geometry(RememberedGeometry::from_entries(
            remembered_geometry::load(&path),
        ));
        GeometryWriter::start(path)
            .inspect_err(|error| {
                warn!(%error, "cannot start the remembered window geometry writer");
            })
            .ok()
    }

    pub(super) fn persist_remembered_geometry(&mut self) {
        if let Some(entries) = self.take_remembered_geometry_changes()
            && let Some(writer) = &self.geometry_writer
        {
            writer.submit(entries);
        }
    }
}
