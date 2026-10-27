//! per-app floating rectangles that survive closing the window and relogging

mod file;
mod store;

pub(crate) use file::{GeometryWriter, load, state_path};
pub(crate) use store::{Entry, RememberedGeometry};

use tracing::debug;

use super::{ShellState, View, opening::OpeningDecision};
use crate::{
    desktop::{ClosingGeometry, ViewId},
    layout::LayoutRect,
};

impl ShellState {
    pub(crate) fn replace_remembered_geometry(&mut self, store: RememberedGeometry) {
        self.remembered_geometry = store;
    }

    pub(crate) fn take_remembered_geometry_changes(&mut self) -> Option<Vec<Entry>> {
        self.remembered_geometry.take_changes()
    }

    /// floats an opening view at its app's remembered rectangle, if it has one
    pub(super) fn restore_remembered_geometry(
        &mut self,
        id: ViewId,
        decision: &OpeningDecision,
    ) -> bool {
        self.remembered_rect(id, decision)
            .is_some_and(|rect| self.desktop.restore_floating_geometry(id, rect))
    }

    pub(super) fn remembered_rect(
        &self,
        id: ViewId,
        decision: &OpeningDecision,
    ) -> Option<LayoutRect> {
        if decision.policy().remember_geometry() != Some(true) {
            return None;
        }
        let app_id = decision.identity().app_id();
        match self.remembered_rect_or_refusal(id, decision) {
            Ok(rect) => {
                debug!(?id, app_id, ?rect, "restoring remembered geometry");
                Some(rect)
            }
            Err(reason) => {
                debug!(?id, app_id, reason, "did not restore remembered geometry");
                None
            }
        }
    }

    fn remembered_rect_or_refusal(
        &self,
        id: ViewId,
        decision: &OpeningDecision,
    ) -> Result<LayoutRect, &'static str> {
        let identity = decision.identity();
        let policy = decision.effective_policy();
        if identity.is_dialog() || identity.is_transient() {
            return Err("dialog or transient");
        }
        if policy.size().is_some() || policy.position().is_some() {
            return Err("the rule sets size or position");
        }
        if policy.floating() == Some(false)
            || policy.maximized() == Some(true)
            || policy.fullscreen() == Some(true)
        {
            return Err("the rule tiles or covers the window");
        }
        let app = identity.app_id().ok_or("no app id")?;
        let output = self
            .desktop
            .remembered_output_key(id)
            .ok_or("no output yet")?;
        let rect = self
            .remembered_geometry
            .get(app, &output)
            .ok_or("nothing remembered on this output")?;
        if self.app_mapped_on(app, &output, id) {
            return Err("another window of this app is open on this output");
        }
        Ok(rect)
    }

    /// records or forgets a mapped view's rectangle; call before the view is dropped
    pub(super) fn remember_closing_geometry(&mut self, id: ViewId) {
        let Some(decision) = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(View::opening_decision)
            .filter(|decision| decision.policy().remember_geometry() == Some(true))
            .filter(|decision| {
                !decision.identity().is_dialog() && !decision.identity().is_transient()
            })
        else {
            return;
        };
        let (Some(app), Some(output), Some(closing)) = (
            decision.identity().app_id(),
            self.desktop.remembered_output_key(id),
            self.desktop.closing_geometry(id),
        ) else {
            return;
        };
        match closing {
            ClosingGeometry::Floating(rect) => {
                debug!(
                    ?id,
                    app_id = app,
                    output,
                    ?rect,
                    "remembered floating geometry"
                );
                self.remembered_geometry.remember(app, &output, rect);
            }
            ClosingGeometry::Tiled => {
                debug!(
                    ?id,
                    app_id = app,
                    output,
                    "forgot geometry of a tiled window"
                );
                self.remembered_geometry.forget(app, &output);
            }
        }
    }

    fn app_mapped_on(&self, app: &str, output: &str, except: ViewId) -> bool {
        self.views.iter().any(|view| {
            view.id() != except
                && self.desktop.is_mapped(view.id())
                && view
                    .opening_decision()
                    .is_some_and(|decision| decision.identity().app_id() == Some(app))
                && self.desktop.remembered_output_key(view.id()).as_deref() == Some(output)
        })
    }

    /// at exit, open windows count as closed so a relogin finds them
    pub(crate) fn remember_open_geometry(&mut self) {
        let open: Vec<ViewId> = self
            .views
            .iter()
            .map(View::id)
            .filter(|id| self.desktop.is_mapped(*id))
            .collect();
        for id in open {
            self.remember_closing_geometry(id);
        }
    }
}
