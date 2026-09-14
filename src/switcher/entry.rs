use crate::{desktop::ViewId, shell::ViewIcon};

/// bytes of window text one row may carry. Titles are client-controlled, and
/// the row is elided to the panel width long before this, so the bound only has
/// to keep the rasterizer's input finite
const TEXT_BYTES: usize = 256;

const UNTITLED: &str = "Untitled window";

/// one window the switcher offers
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SwitcherEntry {
    id: ViewId,
    title: String,
    app_id: String,
    icon: Option<ViewIcon>,
}

impl SwitcherEntry {
    pub(crate) fn new(
        id: ViewId,
        title: Option<&str>,
        app_id: Option<&str>,
        icon: Option<ViewIcon>,
    ) -> Self {
        Self {
            id,
            title: bounded(title.map(str::trim).filter(|title| !title.is_empty())),
            app_id: bounded(app_id.map(str::trim).filter(|app_id| !app_id.is_empty())),
            icon,
        }
    }

    pub(crate) const fn id(&self) -> ViewId {
        self.id
    }

    /// the window's own title, or a placeholder when it has none
    pub(crate) fn title(&self) -> &str {
        if self.title.is_empty() {
            UNTITLED
        } else {
            &self.title
        }
    }

    /// the application identity drawn beneath the title, empty when unknown
    pub(crate) fn app_id(&self) -> &str {
        &self.app_id
    }

    pub(crate) fn icon(&self) -> Option<&ViewIcon> {
        self.icon.as_ref()
    }
}

fn bounded(text: Option<&str>) -> String {
    let Some(text) = text else {
        return String::new();
    };
    let mut end = text.len().min(TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text[..end].to_owned()
}
