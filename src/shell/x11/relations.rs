use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    xwayland::{
        X11Surface,
        xwm::{WmWindowProperty, WmWindowType},
    },
};
use tracing::info;

use crate::shell::{ShellState, View};

impl ShellState {
    pub(crate) fn x11_pid(&self, window: u32) -> Option<u32> {
        self.views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .and_then(View::x11_surface)
            .or_else(|| {
                self.pending_x11
                    .iter()
                    .find(|pending| pending.surface.window_id() == window)
                    .map(|pending| pending.surface.clone())
            })
            .and_then(|surface| surface.pid())
    }

    pub(crate) fn x11_startup_id(&self, window: u32) -> Option<String> {
        self.views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .and_then(View::x11_surface)
            .and_then(|surface| {
                surface
                    .startup_id()
                    .and_then(super::properties::bounded_string)
            })
    }

    pub(crate) fn focused_x11_window(&self) -> Option<u32> {
        let focused = self.desktop.focused()?;
        self.views
            .iter()
            .find(|view| view.id() == focused)
            .and_then(View::x11_window_id)
    }

    pub(crate) fn set_x11_stacking(
        &mut self,
        window: u32,
        stacking: crate::desktop::StackingClass,
    ) -> bool {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .map(View::id)
        else {
            return false;
        };
        self.capture_resize_presentation();
        if !self.desktop.set_stacking_class(id, stacking) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }

    pub(crate) fn set_x11_attention(&mut self, window: u32, urgent: bool) -> bool {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .map(View::id)
        else {
            return false;
        };
        let changed = self.desktop.set_urgent_state(id, urgent);
        if changed {
            self.sync_toplevel_configure(id);
        }
        changed
    }

    pub(crate) fn set_pending_x11_state(
        &mut self,
        window: u32,
        update: impl FnOnce(&mut super::properties::X11Properties),
    ) -> bool {
        let Some(pending) = self
            .pending_x11
            .iter_mut()
            .find(|pending| pending.surface.window_id() == window)
        else {
            return false;
        };
        update(&mut pending.properties);
        true
    }

    /// records one managed X11 window's `_NET_WM_ICON`
    pub(crate) fn set_x11_icon(&mut self, window: u32, icon: Option<crate::shell::ViewIcon>) {
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.x11_window_id() == Some(window))
        {
            view.set_x11_icon(icon);
        } else if let Some(pending) = self
            .pending_x11
            .iter_mut()
            .find(|pending| pending.surface.window_id() == window)
        {
            pending.icon = icon;
        }
    }

    pub(crate) fn refresh_pending_x11_properties(&mut self, window: u32) {
        if let Some(pending) = self
            .pending_x11
            .iter_mut()
            .find(|pending| pending.surface.window_id() == window)
        {
            pending.properties = super::properties::X11Properties::capture(&pending.surface);
        }
    }

    pub(crate) fn refresh_x11_properties(&mut self, window: u32, property: WmWindowProperty) {
        let Some((id, surface)) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .and_then(|view| view.x11_surface().map(|surface| (view.id(), surface)))
            .or_else(|| {
                self.pending_x11
                    .iter()
                    .find(|pending| pending.surface.window_id() == window)
                    .map(|pending| (pending.id, pending.surface.clone()))
            })
        else {
            return;
        };
        let properties = super::properties::X11Properties::capture(&surface);
        // Metadata notifications must not replace a held presentation. In
        // particular, pointer entry can update a client's title or WM_HINTS
        // while another output is sliding or a tiled drop is animating.
        match property {
            WmWindowProperty::Title
            | WmWindowProperty::Class
            | WmWindowProperty::StartupId
            | WmWindowProperty::Pid
            | WmWindowProperty::Opacity
            | WmWindowProperty::FrameExtents
            | WmWindowProperty::Other(_) => return,
            WmWindowProperty::Hints | WmWindowProperty::Protocols => {
                self.desktop
                    .set_auto_focus_on_map(id, properties.focus_intent.accepts_automatic_focus());
                if self.desktop.set_urgent_state(id, properties.urgent) {
                    self.sync_toplevel_configure(id);
                }
                return;
            }
            WmWindowProperty::NormalHints => {
                // Resize increments/base size are not layout constraints, and
                // xterm republishes them after every configure. Retaining the
                // supported constraints needs no presentation until they turn
                // a tiled client into a fixed-size floating window.
                self.desktop.set_size_hints(id, properties.size_hints);
                if !properties.floating || self.desktop.is_floating(id) {
                    return;
                }
            }
            WmWindowProperty::MotifHints => {
                if self.desktop.is_borderless(id) == properties.borderless {
                    return;
                }
            }
            WmWindowProperty::TransientFor | WmWindowProperty::WindowType => {}
        }
        let mapped = self.desktop.is_mapped(id);
        if mapped {
            self.capture_resize_presentation();
        }
        match property {
            WmWindowProperty::MotifHints => {
                self.desktop.set_borderless(id, properties.borderless);
            }
            WmWindowProperty::NormalHints => {
                self.desktop
                    .set_initial_floating_size(id, properties.initial_size);
            }
            WmWindowProperty::TransientFor | WmWindowProperty::WindowType => {
                if properties.floating && !self.desktop.is_floating(id) {
                    self.desktop
                        .set_initial_floating_size(id, properties.initial_size);
                }
                self.desktop
                    .set_auto_focus_on_map(id, properties.focus_intent.accepts_automatic_focus());
                self.apply_x11_dialog_policy(id, &surface);
            }
            _ => unreachable!("metadata-only properties returned before presentation capture"),
        }
        if mapped {
            self.stage_resize_transaction();
        }
        self.sync_toplevel_configures();
    }

    pub(super) fn apply_x11_dialog_policy(
        &mut self,
        id: crate::desktop::ViewId,
        surface: &X11Surface,
    ) {
        let parent = surface.is_transient_for().and_then(|parent| {
            self.views
                .iter()
                .find(|view| view.x11_window_id() == Some(parent))
                .map(View::id)
                .or_else(|| {
                    self.pending_x11
                        .iter()
                        .find(|pending| pending.surface.window_id() == parent)
                        .map(|pending| pending.id)
                })
        });
        self.desktop.set_view_parent(id, parent);
        if let Some(parent) = parent
            && self.desktop.set_dialog_parent(id, parent)
        {
            return;
        }
        let floating = surface.is_transient_for().is_some()
            || surface.is_modal()
            || surface
                .window_type()
                .is_some_and(|kind| kind != WmWindowType::Normal);
        if floating {
            self.desktop.set_dialog_floating(id);
        }
    }

    pub(super) fn remove_managed_x11_representation(&mut self, window: u32) -> Option<WlSurface> {
        if let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window)
        {
            let pending = self.pending_x11.remove(index);
            self.desktop.remove_view(pending.id);
            return pending.root;
        }
        let index = self
            .views
            .iter()
            .position(|view| view.x11_window_id() == Some(window))?;
        self.capture_resize_presentation();
        let view = self.views.remove(index);
        let root = view.root_surface().clone();
        self.cancel_floating_resize(view.id());
        self.close_minimize_presentation(view.id());
        self.desktop.remove_view(view.id());
        self.forget_resize_view(view.id());
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        info!(window, surface = ?root.id(), "transitioned managed X11 representation to unmanaged");
        Some(root)
    }

    pub(super) fn publish_x11(&mut self, window: u32) -> Option<WlSurface> {
        let index = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window && pending.root.is_some())?;
        let pending = self.pending_x11.remove(index);
        let root = pending.root?;
        let opening = pending.opening?;
        let appearance = self.appearance_rules.resolve(opening.identity());
        // a reload may have landed between the map request and here
        self.desktop
            .set_rule_border_width(pending.id, appearance.border_width());
        let mut view = View::new_x11(
            pending.id,
            pending.surface.clone(),
            root.clone(),
            self.x11_coordinates,
            opening,
            appearance,
        );
        view.set_x11_icon(pending.icon);
        let metadata = super::properties::X11Metadata::capture(&pending.surface);
        info!(
            view = ?view.id(),
            window,
            surface = ?root.id(),
            title = ?metadata.title,
            class = ?metadata.class,
            instance = ?metadata.instance,
            pid = ?metadata.pid,
            startup_id = ?metadata.startup_id,
            window_type = ?metadata.window_type,
            "published complete managed X11 view"
        );
        self.views.push(view);
        Some(root)
    }
}
