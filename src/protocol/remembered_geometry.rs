use super::State;
use crate::shell::remembered_geometry::{Entry, RememberedGeometry};

impl State {
    pub(crate) fn replace_remembered_geometry(&mut self, store: RememberedGeometry) {
        self.shell.replace_remembered_geometry(store);
    }

    pub(crate) fn take_remembered_geometry_changes(&mut self) -> Option<Vec<Entry>> {
        self.shell.take_remembered_geometry_changes()
    }

    pub(crate) fn remember_open_geometry(&mut self) {
        self.shell.remember_open_geometry();
    }
}
