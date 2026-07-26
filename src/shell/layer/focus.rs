use smithay::{
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::shell::wlr_layer::{KeyboardInteractivity, Layer},
};

use super::LayerScene;

impl LayerScene {
    pub(crate) fn keyboard_focus(
        &self,
        selected_output: Option<&str>,
        fullscreen: bool,
    ) -> Option<WlSurface> {
        self.records
            .iter()
            .filter(|record| {
                record.mapped
                    && record.resolved_output.as_ref().map(Output::name).as_deref()
                        == selected_output
            })
            .filter_map(|record| {
                if fullscreen && record.layer != Layer::Overlay {
                    return None;
                }
                focus_rank(
                    record.layer,
                    record.keyboard_interactivity,
                    self.on_demand_focus == Some(record.id),
                )
                .map(|rank| (rank, record.id.0, record.surface.wl_surface().clone()))
            })
            .max_by_key(|(rank, id, _)| (*rank, *id))
            .map(|(_, _, surface)| surface)
    }

    pub(crate) fn focus_on_click(&mut self, surface: &WlSurface) -> bool {
        let Some(record) = self
            .records
            .iter()
            .find(|record| record.mapped && record.surface.wl_surface() == surface)
        else {
            return false;
        };
        if record.keyboard_interactivity != KeyboardInteractivity::OnDemand {
            return false;
        }
        let changed = self.on_demand_focus != Some(record.id);
        self.on_demand_focus = Some(record.id);
        changed
    }

    pub(crate) fn clear_on_demand_focus(&mut self) -> bool {
        self.on_demand_focus.take().is_some()
    }

    pub(super) fn repair_on_demand_focus(&mut self, index: usize, was_mapped: bool) {
        let record = &self.records[index];
        if record.mapped
            && !was_mapped
            && record.keyboard_interactivity == KeyboardInteractivity::OnDemand
        {
            self.on_demand_focus = Some(record.id);
        } else {
            self.repair_focus_marker();
        }
    }

    pub(super) fn repair_focus_marker(&mut self) -> bool {
        let valid = self.on_demand_focus.is_some_and(|focused| {
            self.records.iter().any(|record| {
                record.id == focused
                    && record.mapped
                    && record.keyboard_interactivity == KeyboardInteractivity::OnDemand
                    && record.resolved_output.is_some()
            })
        });
        if valid {
            false
        } else {
            self.on_demand_focus.take().is_some()
        }
    }
}

fn focus_rank(
    layer: Layer,
    interactivity: KeyboardInteractivity,
    on_demand_focused: bool,
) -> Option<(u8, u8)> {
    let layer = match layer {
        Layer::Overlay => 4,
        Layer::Top => 3,
        Layer::Bottom => 2,
        Layer::Background => 1,
    };
    let interactivity = match interactivity {
        KeyboardInteractivity::Exclusive => 2,
        KeyboardInteractivity::OnDemand if on_demand_focused => 1,
        KeyboardInteractivity::None | KeyboardInteractivity::OnDemand => return None,
    };
    Some((layer, interactivity))
}

#[cfg(test)]
mod tests {
    use smithay::wayland::shell::wlr_layer::{KeyboardInteractivity, Layer};

    use super::focus_rank;

    #[test]
    fn keyboard_focus_precedence_follows_layer_and_interactivity() {
        assert!(
            focus_rank(Layer::Overlay, KeyboardInteractivity::OnDemand, true)
                > focus_rank(Layer::Top, KeyboardInteractivity::Exclusive, false)
        );
        assert!(
            focus_rank(Layer::Top, KeyboardInteractivity::Exclusive, false)
                > focus_rank(Layer::Top, KeyboardInteractivity::OnDemand, true)
        );
        assert_eq!(
            focus_rank(Layer::Overlay, KeyboardInteractivity::None, false),
            None
        );
        assert_eq!(
            focus_rank(Layer::Overlay, KeyboardInteractivity::OnDemand, false),
            None
        );
    }
}
