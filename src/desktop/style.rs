//! the output and workspace levels of the appearance override chain

use sweets_config::{ScrollingConfig, ScrollingOverride};

use super::{DesktopState, ViewMode, WorkspaceRecord, WorkspaceRef};
use crate::layout::{LayoutEdges, LayoutGaps, StyleLayer};

/// what one connected output overrides, resolved from its monitor rule
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct OutputOverride {
    connector: String,
    style: StyleLayer,
    scrolling: ScrollingOverride,
    struts: Option<LayoutEdges>,
}

/// the output level, keyed by connector name
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct OutputOverrides(Vec<OutputOverride>);

impl OutputOverrides {
    /// builds the output level from monitor rules already resolved to connectors
    pub(crate) fn from_resolved_rules(rules: &[sweets_config::MonitorRule]) -> Self {
        Self(
            rules
                .iter()
                .filter(|rule| {
                    !rule.style().is_empty()
                        || rule.struts().is_some()
                        || rule.scrolling() != ScrollingOverride::default()
                })
                .filter_map(|rule| {
                    Some(OutputOverride {
                        connector: rule.connector()?.to_owned(),
                        style: StyleLayer::from_config(rule.style()),
                        scrolling: rule.scrolling(),
                        struts: rule.struts().map(LayoutEdges::from_config),
                    })
                })
                .collect(),
        )
    }

    fn get(&self, connector: &str) -> Option<&OutputOverride> {
        self.0.iter().find(|entry| entry.connector == connector)
    }

    pub(super) fn style_for(&self, connector: &str) -> StyleLayer {
        self.get(connector)
            .map_or_else(StyleLayer::default, |entry| entry.style)
    }

    #[cfg(test)]
    pub(crate) fn test(entries: &[(&str, StyleLayer, Option<LayoutEdges>)]) -> Self {
        Self(
            entries
                .iter()
                .map(|(connector, style, struts)| OutputOverride {
                    connector: (*connector).to_owned(),
                    style: *style,
                    scrolling: ScrollingOverride::default(),
                    struts: *struts,
                })
                .collect(),
        )
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct WorkspaceOverride {
    style: StyleLayer,
    layout: sweets_config::WorkspaceLayoutOverride,
    open_as_floating: bool,
    name: Option<String>,
}

/// the workspace level, one entry per workspace number
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct WorkspaceOverrides(
    [WorkspaceOverride; sweets_config::WORKSPACE_COUNT_MAX as usize],
);

impl WorkspaceOverrides {
    pub(crate) fn from_rules(rules: &[sweets_config::WorkspaceRule]) -> Self {
        let mut overrides = Self::default();
        for rule in rules {
            if let Some(entry) = overrides.entry_mut(rule.number()) {
                *entry = WorkspaceOverride {
                    style: StyleLayer::from_config(rule.style()),
                    layout: rule.layout_settings(),
                    open_as_floating: rule.open_as_floating().unwrap_or(false),
                    name: rule.name().map(str::to_owned),
                };
            }
        }
        overrides
    }

    fn get(&self, number: u8) -> Option<&WorkspaceOverride> {
        usize::from(number)
            .checked_sub(1)
            .and_then(|index| self.0.get(index))
    }

    pub(super) fn name(&self, number: u8) -> Option<&str> {
        self.get(number).and_then(|entry| entry.name.as_deref())
    }

    pub(super) fn opens_floating(&self, number: u8) -> bool {
        self.get(number).is_some_and(|entry| entry.open_as_floating)
    }

    pub(super) fn layout_for(
        &self,
        workspace: WorkspaceRef,
    ) -> sweets_config::WorkspaceLayoutOverride {
        workspace
            .numbered()
            .and_then(|id| self.get(id.number()))
            .map_or_else(Default::default, |entry| entry.layout)
    }

    pub(super) fn style_for(&self, workspace: WorkspaceRef) -> StyleLayer {
        workspace
            .numbered()
            .and_then(|id| self.get(id.number()))
            .map_or_else(Default::default, |entry| entry.style)
    }

    pub(super) fn opening_floating_defaults(
        &self,
    ) -> [bool; sweets_config::WORKSPACE_COUNT_MAX as usize] {
        std::array::from_fn(|index| self.opens_floating(index as u8 + 1))
    }

    fn entry_mut(&mut self, number: u8) -> Option<&mut WorkspaceOverride> {
        usize::from(number)
            .checked_sub(1)
            .and_then(|index| self.0.get_mut(index))
    }

    #[cfg(test)]
    pub(crate) fn test(entries: &[(u8, StyleLayer, Option<crate::layout::LayoutKind>)]) -> Self {
        let mut overrides = Self::default();
        for (number, style, layout) in entries {
            if let Some(entry) = overrides.entry_mut(*number) {
                *entry = WorkspaceOverride {
                    style: *style,
                    layout: sweets_config::WorkspaceLayoutOverride {
                        layout: *layout,
                        ..Default::default()
                    },
                    open_as_floating: false,
                    name: None,
                };
            }
        }
        overrides
    }
}

impl DesktopState {
    /// installs the output level, re-deriving work areas and retiling what moved
    pub(crate) fn replace_output_overrides(&mut self, overrides: OutputOverrides) -> bool {
        self.update_workspace_layouts(super::WorkspaceLayoutUpdate {
            output_overrides: Some(overrides),
            ..Default::default()
        })
    }

    #[cfg(test)]
    pub(crate) fn replace_workspace_overrides(&mut self, overrides: WorkspaceOverrides) -> bool {
        self.update_workspace_layouts(super::WorkspaceLayoutUpdate {
            overrides: Some(overrides),
            ..Default::default()
        })
    }

    /// the reserved margin one output removes from its work area
    pub(super) fn struts_for_output(&self, connector: &str) -> LayoutEdges {
        self.output_overrides
            .get(connector)
            .and_then(|entry| entry.struts)
            .unwrap_or(self.struts)
    }

    pub(super) fn gaps_for(&self, workspace: &WorkspaceRecord) -> LayoutGaps {
        let [output, place] = self.place_layers(workspace.id);
        let layout = self.layout_styles.get(workspace.layout);
        let configured = layout.over_gaps(place.over_gaps(output.over_gaps(self.gaps)));
        match workspace.runtime_gaps {
            Some(super::RuntimeGaps::Visible(gaps)) => gaps,
            Some(super::RuntimeGaps::Hidden(_)) => LayoutGaps::default(),
            None => configured,
        }
    }

    /// the border width a view inherits when no window rule sets one
    pub(super) fn style_border_width(&self, view: &super::ViewRecord) -> i32 {
        self.style_value(view, StyleLayer::border_width)
            .unwrap_or(self.border.width)
    }

    /// the corner radius the chain sets for a view, before sweets.window
    pub(crate) fn style_corner_radius(
        &self,
        id: super::ViewId,
    ) -> Option<sweets_config::CornerRadius> {
        self.style_value(self.view(id)?, StyleLayer::corner_radius)
    }

    /// the most specific level that sets a value, the layout counting only for tiles
    fn style_value<T>(
        &self,
        view: &super::ViewRecord,
        value: impl Fn(StyleLayer) -> Option<T>,
    ) -> Option<T> {
        let workspace = self.workspace(view.workspace)?;
        let [output, place] = self.place_layers(workspace.id);
        let layout =
            (view.mode == ViewMode::Tiled).then(|| self.layout_styles.get(workspace.layout));
        layout
            .and_then(&value)
            .or_else(|| value(place))
            .or_else(|| value(output))
    }

    /// the output and workspace layers workspace resolves through
    fn place_layers(&self, workspace: WorkspaceRef) -> [StyleLayer; 2] {
        let output = self
            .style_output_name(workspace)
            .map(|name| self.output_overrides.style_for(name))
            .unwrap_or_default();
        let place = self.workspace_overrides.style_for(workspace);
        [output, place]
    }

    pub(super) fn scrolling_for(&self, workspace: WorkspaceRef) -> ScrollingConfig {
        let monitor = self
            .style_output_name(workspace)
            .and_then(|name| self.output_overrides.get(name));
        let base = monitor.map_or(self.scrolling, |entry| {
            entry.scrolling.apply(self.scrolling)
        });
        self.workspace_overrides
            .layout_for(workspace)
            .scrolling
            .apply(base)
    }

    /// the output whose values a workspace takes: where it is shown, else its home
    fn style_output_name(&self, workspace: WorkspaceRef) -> Option<&str> {
        let output = self.output_id_for_workspace(workspace).or_else(|| {
            let numbered = workspace.numbered()?;
            numbered
                .output()
                .or_else(|| self.workspace(workspace)?.home_output)
        })?;
        self.outputs
            .iter()
            .find(|record| record.id == output)
            .map(|record| record.name.as_str())
    }

    pub(super) fn retile_shown_workspaces(&mut self) {
        let shown = self
            .outputs
            .iter()
            .filter_map(|output| output.workspace.map(WorkspaceRef::from))
            .chain(self.visible_special_ref())
            .chain(
                self.scratchpad_refs()
                    .filter(|workspace| self.output_id_for_workspace(*workspace).is_some()),
            )
            .collect::<Vec<_>>();
        for workspace in shown {
            self.retile_workspace(workspace);
        }
    }
}
