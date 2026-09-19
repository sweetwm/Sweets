pub(crate) mod lua;

use std::sync::Arc;

use crate::StringMatch;

/// most `sweets.permission` declarations one configuration may hold
pub const PERMISSION_RULE_LIMIT: usize = 64;

/// a group of privileged Wayland globals a permission rule can name
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionProtocol {
    /// wlr-screencopy and ext-image-copy-capture with their source managers
    Screencopy,
    /// virtual pointer and virtual keyboard
    VirtualInput,
    /// wlr-data-control and ext-data-control
    DataControl,
    /// wlr-gamma-control
    GammaControl,
    /// wlr-output-management
    OutputManagement,
}

impl PermissionProtocol {
    /// every protocol group, in the order diagnostics list them
    pub const ALL: [Self; 5] = [
        Self::Screencopy,
        Self::VirtualInput,
        Self::DataControl,
        Self::GammaControl,
        Self::OutputManagement,
    ];

    /// stable Lua-facing spelling
    pub const fn name(self) -> &'static str {
        match self {
            Self::Screencopy => "screencopy",
            Self::VirtualInput => "virtual_input",
            Self::DataControl => "data_control",
            Self::GammaControl => "gamma_control",
            Self::OutputManagement => "output_management",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|protocol| protocol.name() == name)
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// a set of protocol groups
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PermissionSet(u8);

impl PermissionSet {
    /// every protocol group
    pub const ALL: Self = Self((1 << PermissionProtocol::ALL.len()) - 1);

    /// no protocol group
    pub const NONE: Self = Self(0);

    /// whether the set holds protocol
    pub const fn contains(self, protocol: PermissionProtocol) -> bool {
        self.0 & protocol.bit() != 0
    }

    /// whether the set holds nothing
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = PermissionProtocol> {
        PermissionProtocol::ALL
            .into_iter()
            .filter(move |protocol| self.contains(*protocol))
    }

    /// every group this set does not hold
    pub const fn complement(self) -> Self {
        Self(!self.0 & Self::ALL.0)
    }

    pub(crate) fn insert(&mut self, protocol: PermissionProtocol) -> bool {
        let added = !self.contains(protocol);
        self.0 |= protocol.bit();
        added
    }

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

/// what a matching rule does to the groups it names
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionMode {
    Allow,
    Deny,
}

impl PermissionMode {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

/// one sweets.permission declaration
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionRule {
    program: StringMatch,
    protocols: PermissionSet,
    mode: PermissionMode,
}

impl PermissionRule {
    pub(crate) fn new(
        program: StringMatch,
        protocols: PermissionSet,
        mode: PermissionMode,
    ) -> Self {
        Self {
            program,
            protocols,
            mode,
        }
    }

    /// the matcher over the client's executable path
    pub fn program(&self) -> &StringMatch {
        &self.program
    }

    /// the groups this rule decides
    pub fn protocols(&self) -> PermissionSet {
        self.protocols
    }

    /// what the rule does when it matches
    pub fn mode(&self) -> PermissionMode {
        self.mode
    }
}

/// which programs may bind the privileged globals
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionPolicy {
    enforce: bool,
    rules: Arc<[PermissionRule]>,
}

impl PermissionPolicy {
    /// whether the rules apply at all, off grants every group to every client
    pub fn enforce(&self) -> bool {
        self.enforce
    }

    /// the rules in declaration order
    pub fn rules(&self) -> &[PermissionRule] {
        &self.rules
    }

    /// the groups a client running program may bind
    pub fn grants(&self, program: Option<&str>) -> PermissionSet {
        if !self.enforce {
            return PermissionSet::ALL;
        }
        let Some(program) = program else {
            return PermissionSet::NONE;
        };
        self.rules
            .iter()
            .filter(|rule| rule.program.matches(program))
            .fold(PermissionSet::NONE, |granted, rule| match rule.mode {
                PermissionMode::Allow => granted.union(rule.protocols),
                PermissionMode::Deny => granted.without(rule.protocols),
            })
    }

    pub(crate) fn set_enforce(&mut self, enforce: bool) {
        self.enforce = enforce;
    }

    pub(crate) fn set_rules(&mut self, rules: Arc<[PermissionRule]>) {
        self.rules = rules;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PermissionMode, PermissionPolicy, PermissionProtocol, PermissionRule, PermissionSet,
    };
    use crate::{StringMatch, StringPredicate};

    fn rule(
        predicate: StringPredicate,
        pattern: &str,
        protocols: &[PermissionProtocol],
        mode: PermissionMode,
    ) -> PermissionRule {
        let mut set = PermissionSet::NONE;
        for protocol in protocols {
            set.insert(*protocol);
        }
        let program = StringMatch::new(predicate, pattern.to_owned(), false)
            .unwrap_or_else(|| unreachable!("the test patterns are not empty"));
        PermissionRule::new(program, set, mode)
    }

    fn policy(rules: Vec<PermissionRule>) -> PermissionPolicy {
        let mut policy = PermissionPolicy::default();
        policy.set_enforce(true);
        policy.set_rules(rules.into());
        policy
    }

    #[test]
    fn enforcement_off_grants_everything_even_to_an_unknown_program() {
        let policy = PermissionPolicy::default();
        assert_eq!(policy.grants(None), PermissionSet::ALL);
        assert_eq!(policy.grants(Some("/usr/bin/foot")), PermissionSet::ALL);
    }

    #[test]
    fn an_empty_list_denies_everything_and_an_unknown_program_gets_nothing() {
        let empty = policy(Vec::new());
        assert_eq!(empty.grants(Some("/usr/bin/grim")), PermissionSet::NONE);

        let allowing = policy(vec![rule(
            StringPredicate::Prefix,
            "/",
            &PermissionProtocol::ALL,
            PermissionMode::Allow,
        )]);
        assert_eq!(allowing.grants(None), PermissionSet::NONE);
    }

    #[test]
    fn a_rule_grants_only_what_it_names_to_what_it_matches() {
        let policy = policy(vec![rule(
            StringPredicate::Exact,
            "/usr/bin/grim",
            &[PermissionProtocol::Screencopy],
            PermissionMode::Allow,
        )]);
        let grim = policy.grants(Some("/usr/bin/grim"));
        assert!(grim.contains(PermissionProtocol::Screencopy));
        assert!(!grim.contains(PermissionProtocol::VirtualInput));
        // exact is not prefix: a path that merely starts with it is unmatched
        assert_eq!(policy.grants(Some("/usr/bin/grimace")), PermissionSet::NONE);
    }

    #[test]
    fn the_last_matching_rule_decides_each_protocol() {
        let broad_then_narrow = policy(vec![
            rule(
                StringPredicate::Prefix,
                "/usr/bin/",
                &[
                    PermissionProtocol::Screencopy,
                    PermissionProtocol::DataControl,
                ],
                PermissionMode::Allow,
            ),
            rule(
                StringPredicate::Exact,
                "/usr/bin/evil",
                &[PermissionProtocol::Screencopy],
                PermissionMode::Deny,
            ),
        ]);
        let evil = broad_then_narrow.grants(Some("/usr/bin/evil"));
        assert!(!evil.contains(PermissionProtocol::Screencopy));
        // the deny names one group, so the broad allow still holds the other
        assert!(evil.contains(PermissionProtocol::DataControl));
        assert!(
            broad_then_narrow
                .grants(Some("/usr/bin/grim"))
                .contains(PermissionProtocol::Screencopy)
        );

        let narrow_then_broad = policy(vec![
            rule(
                StringPredicate::Exact,
                "/usr/bin/evil",
                &[PermissionProtocol::Screencopy],
                PermissionMode::Deny,
            ),
            rule(
                StringPredicate::Prefix,
                "/usr/bin/",
                &[PermissionProtocol::Screencopy],
                PermissionMode::Allow,
            ),
        ]);
        assert!(
            narrow_then_broad
                .grants(Some("/usr/bin/evil"))
                .contains(PermissionProtocol::Screencopy)
        );
    }
}
