use std::sync::Arc;

const VIEW_IDENTITY_STRING_BYTES: usize = 512;

/// protocol family used by one managed view
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewBackend {
    /// native XDG shell view
    Xdg,
    /// x11 view managed through Sweets' rootless XWayland server
    XWayland,
}

impl ViewBackend {
    /// stable Lua-facing backend name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Xdg => "xdg",
            Self::XWayland => "xwayland",
        }
    }
}

/// bounded, protocol-neutral metadata used for one opening-rule decision
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewIdentity {
    backend: ViewBackend,
    app_id: Option<String>,
    title: Option<String>,
    class: Option<String>,
    instance: Option<String>,
    dialog: bool,
    transient: bool,
    at_startup: bool,
    sandbox: SandboxIdentity,
}

impl ViewIdentity {
    /// builds an identity for a native XDG view
    pub fn xdg(
        app_id: Option<String>,
        title: Option<String>,
        dialog: bool,
        transient: bool,
    ) -> Self {
        Self {
            backend: ViewBackend::Xdg,
            app_id: bounded_identity_string(app_id),
            title: bounded_identity_string(title),
            class: None,
            instance: None,
            dialog,
            transient,
            at_startup: false,
            sandbox: SandboxIdentity::default(),
        }
    }

    /// builds an identity for an X11 view.
    pub fn xwayland(
        class: Option<String>,
        instance: Option<String>,
        title: Option<String>,
        dialog: bool,
        transient: bool,
    ) -> Self {
        let class = bounded_identity_string(class);
        Self {
            backend: ViewBackend::XWayland,
            app_id: class.clone(),
            title: bounded_identity_string(title),
            class,
            instance: bounded_identity_string(instance),
            dialog,
            transient,
            at_startup: false,
            sandbox: SandboxIdentity::default(),
        }
    }

    /// records whether this view opened inside the compositor's startup window
    #[must_use]
    pub fn with_at_startup(mut self, at_startup: bool) -> Self {
        self.at_startup = at_startup;
        self
    }

    /// attaches connection metadata to a native view, X11 has no sandbox identity
    #[must_use]
    pub fn with_sandbox(mut self, sandbox: SandboxIdentity) -> Self {
        if self.backend == ViewBackend::Xdg {
            self.sandbox = sandbox;
        }
        self
    }

    pub fn sandbox(&self) -> &SandboxIdentity {
        &self.sandbox
    }

    /// view protocol family
    pub fn backend(&self) -> ViewBackend {
        self.backend
    }

    /// shared rule-facing app ID: XDG app ID or X11 class
    pub fn app_id(&self) -> Option<&str> {
        self.app_id.as_deref()
    }

    /// initial bounded title
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// original X11 class, when this is an XWayland view
    pub fn class(&self) -> Option<&str> {
        self.class.as_deref()
    }

    /// original X11 instance, when this is an XWayland view
    pub fn instance(&self) -> Option<&str> {
        self.instance.as_deref()
    }

    /// whether protocol metadata identifies this view as a dialog
    pub fn is_dialog(&self) -> bool {
        self.dialog
    }

    /// whether this view has an opening parent or transient for relationship
    pub fn is_transient(&self) -> bool {
        self.transient
    }

    /// whether this view opened inside the compositor's startup window
    pub fn is_at_startup(&self) -> bool {
        self.at_startup
    }

    pub(super) fn dialog(&self) -> bool {
        self.dialog
    }

    pub(super) fn transient(&self) -> bool {
        self.transient
    }

    pub(super) fn at_startup(&self) -> bool {
        self.at_startup
    }
}

/// immutable launcher metadata shared by a connection and its native views
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SandboxIdentity {
    engine: Option<Arc<str>>,
    app_id: Option<Arc<str>>,
}

impl SandboxIdentity {
    /// bounds both values to the same UTF-8 limit as other view identity strings
    pub fn new(engine: Option<String>, app_id: Option<String>) -> Self {
        Self {
            engine: bounded_identity_string(engine).map(Arc::from),
            app_id: bounded_identity_string(app_id).map(Arc::from),
        }
    }

    pub fn engine(&self) -> Option<&str> {
        self.engine.as_deref()
    }

    pub fn app_id(&self) -> Option<&str> {
        self.app_id.as_deref()
    }
}

fn bounded_identity_string(value: Option<String>) -> Option<String> {
    let mut value = value.filter(|value| !value.is_empty())?;
    if value.len() > VIEW_IDENTITY_STRING_BYTES {
        let mut end = VIEW_IDENTITY_STRING_BYTES;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        value.truncate(end);
    }
    Some(value)
}
