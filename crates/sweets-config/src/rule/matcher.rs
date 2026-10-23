use crate::StringMatch;

use super::{ViewBackend, ViewIdentity, WINDOW_RULE_EXCLUDE_LIMIT};

/// bounded predicates for one clause of a window rule
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RulePredicates {
    pub(crate) backend: Option<ViewBackend>,
    pub(crate) app_id: Option<StringMatch>,
    pub(crate) instance: Option<StringMatch>,
    pub(crate) sandbox_engine: Option<StringMatch>,
    pub(crate) sandbox_app_id: Option<StringMatch>,
    pub(crate) title: Option<StringMatch>,
    pub(crate) dialog: Option<bool>,
    pub(crate) transient: Option<bool>,
    pub(crate) at_startup: Option<bool>,
}

impl RulePredicates {
    /// required backend, or any backend when omitted
    pub fn backend(&self) -> Option<ViewBackend> {
        self.backend
    }

    /// required predicate over the shared app ID
    pub fn app_id(&self) -> Option<&StringMatch> {
        self.app_id.as_ref()
    }

    /// required X11 instance; native windows and absent instances never match
    pub fn instance(&self) -> Option<&StringMatch> {
        self.instance.as_ref()
    }

    pub fn sandbox_engine(&self) -> Option<&StringMatch> {
        self.sandbox_engine.as_ref()
    }

    pub fn sandbox_app_id(&self) -> Option<&StringMatch> {
        self.sandbox_app_id.as_ref()
    }

    /// required predicate over the initial title
    pub fn title(&self) -> Option<&StringMatch> {
        self.title.as_ref()
    }

    /// required dialog fact
    pub fn dialog(&self) -> Option<bool> {
        self.dialog
    }

    /// required transient fact
    pub fn transient(&self) -> Option<bool> {
        self.transient
    }

    /// required startup-window fact
    pub fn at_startup(&self) -> Option<bool> {
        self.at_startup
    }

    /// whether every predicate this clause declares accepts an opening identity
    pub fn matches(&self, identity: &ViewIdentity) -> bool {
        self.matches_metadata(
            identity.backend(),
            identity.app_id(),
            identity.instance(),
            identity.title(),
            identity.sandbox(),
        ) && self.dialog.is_none_or(|dialog| dialog == identity.dialog())
            && self
                .transient
                .is_none_or(|transient| transient == identity.transient())
            && self
                .at_startup
                .is_none_or(|at_startup| at_startup == identity.at_startup())
    }

    fn matches_metadata(
        &self,
        backend: ViewBackend,
        app_id: Option<&str>,
        instance: Option<&str>,
        title: Option<&str>,
        sandbox: &super::SandboxIdentity,
    ) -> bool {
        self.backend.is_none_or(|required| required == backend)
            && self
                .app_id
                .as_ref()
                .is_none_or(|matcher| app_id.is_some_and(|subject| matcher.matches(subject)))
            && self.instance.as_ref().is_none_or(|matcher| {
                backend == ViewBackend::XWayland
                    && instance.is_some_and(|subject| matcher.matches(subject))
            })
            && self.sandbox_engine.as_ref().is_none_or(|matcher| {
                sandbox
                    .engine()
                    .is_some_and(|subject| matcher.matches(subject))
            })
            && self.sandbox_app_id.as_ref().is_none_or(|matcher| {
                sandbox
                    .app_id()
                    .is_some_and(|subject| matcher.matches(subject))
            })
            && self
                .title
                .as_ref()
                .is_none_or(|matcher| title.is_some_and(|subject| matcher.matches(subject)))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.backend.is_none()
            && self.app_id.is_none()
            && self.instance.is_none()
            && self.sandbox_engine.is_none()
            && self.sandbox_app_id.is_none()
            && self.title.is_none()
            && self.dialog.is_none()
            && self.transient.is_none()
            && self.at_startup.is_none()
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.app_id.as_ref().map_or(0, StringMatch::owned_bytes)
            + self.instance.as_ref().map_or(0, StringMatch::owned_bytes)
            + self.title.as_ref().map_or(0, StringMatch::owned_bytes)
            + self
                .sandbox_engine
                .as_ref()
                .map_or(0, StringMatch::owned_bytes)
            + self
                .sandbox_app_id
                .as_ref()
                .map_or(0, StringMatch::owned_bytes)
    }
}

/// the required and excluded predicates of one window rule
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleMatcher {
    require: RulePredicates,
    exclude: Box<[RulePredicates]>,
}

impl RuleMatcher {
    pub(crate) fn new(
        require: RulePredicates,
        exclude: Vec<RulePredicates>,
    ) -> Result<Self, String> {
        if require.is_empty() && exclude.is_empty() {
            return Err("requires at least one matcher or exclusion".to_owned());
        }
        if exclude.len() > WINDOW_RULE_EXCLUDE_LIMIT {
            return Err(format!("exclusions exceed {WINDOW_RULE_EXCLUDE_LIMIT}"));
        }
        Ok(Self {
            require,
            exclude: exclude.into(),
        })
    }

    /// predicates an identity must satisfy for this rule to apply
    pub fn require(&self) -> &RulePredicates {
        &self.require
    }

    /// clauses that skip this rule, each complete in itself
    pub fn exclude(&self) -> &[RulePredicates] {
        &self.exclude
    }

    /// whether this bounded matcher accepts an opening identity
    pub fn matches(&self, identity: &ViewIdentity) -> bool {
        self.require.matches(identity)
            && !self.exclude.iter().any(|clause| clause.matches(identity))
    }

    /// matches current window metadata without allocating an opening identity
    pub fn matches_metadata(
        &self,
        backend: ViewBackend,
        app_id: Option<&str>,
        instance: Option<&str>,
        title: Option<&str>,
        sandbox: &super::SandboxIdentity,
    ) -> bool {
        self.require
            .matches_metadata(backend, app_id, instance, title, sandbox)
            && !self
                .exclude
                .iter()
                .any(|clause| clause.matches_metadata(backend, app_id, instance, title, sandbox))
    }

    /// which exclusion skipped a rule whose required predicates accepted
    pub fn excluded_by(&self, identity: &ViewIdentity) -> Option<usize> {
        if !self.require.matches(identity) {
            return None;
        }
        self.exclude
            .iter()
            .position(|clause| clause.matches(identity))
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.require.owned_bytes()
            + self
                .exclude
                .iter()
                .map(RulePredicates::owned_bytes)
                .sum::<usize>()
    }
}
