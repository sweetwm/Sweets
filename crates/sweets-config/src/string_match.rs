use mlua::Value;

use crate::lua::{boolean_value, for_each_field, schema_error, string_value};

/// Closed set of bounded, linear-time predicates one string matcher may use
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StringPredicate {
    /// The subject equals the pattern
    Exact,
    /// The subject begins with the pattern
    Prefix,
    /// The subject ends with the pattern
    Suffix,
    /// The pattern occurs anywhere in the subject
    Contains,
}

impl StringPredicate {
    /// Stable Lua-facing spelling
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Prefix => "prefix",
            Self::Suffix => "suffix",
            Self::Contains => "contains",
        }
    }

    const fn parse(key: &str) -> Option<Self> {
        match key.as_bytes() {
            b"exact" => Some(Self::Exact),
            b"prefix" => Some(Self::Prefix),
            b"suffix" => Some(Self::Suffix),
            b"contains" => Some(Self::Contains),
            _ => None,
        }
    }
}

/// One bounded predicate over a client-controlled string
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StringMatch {
    predicate: StringPredicate,
    pattern: String,
    ignore_case: bool,
}

impl StringMatch {
    /// Builds a matcher, rejecting an empty pattern
    pub fn new(predicate: StringPredicate, pattern: String, ignore_case: bool) -> Option<Self> {
        (!pattern.is_empty()).then_some(Self {
            predicate,
            pattern,
            ignore_case,
        })
    }

    /// Case-sensitive equality, the meaning of a bare configured string
    pub fn exact(pattern: String) -> Option<Self> {
        Self::new(StringPredicate::Exact, pattern, false)
    }

    /// Which predicate this matcher applies
    pub fn predicate(&self) -> StringPredicate {
        self.predicate
    }

    /// The configured pattern, never empty
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// Whether comparison folds ASCII case
    pub fn ignore_case(&self) -> bool {
        self.ignore_case
    }

    /// Whether `subject` satisfies this predicate
    pub fn matches(&self, subject: &str) -> bool {
        let subject = subject.as_bytes();
        let pattern = self.pattern.as_bytes();
        match self.predicate {
            StringPredicate::Exact => self.equal(subject, pattern),
            StringPredicate::Prefix => subject
                .get(..pattern.len())
                .is_some_and(|head| self.equal(head, pattern)),
            StringPredicate::Suffix => subject
                .len()
                .checked_sub(pattern.len())
                .and_then(|start| subject.get(start..))
                .is_some_and(|tail| self.equal(tail, pattern)),
            // `windows` panics on a zero-length pattern, which `new` rejects
            StringPredicate::Contains => {
                subject.len() >= pattern.len()
                    && subject
                        .windows(pattern.len())
                        .any(|window| self.equal(window, pattern))
            }
        }
    }

    fn equal(&self, left: &[u8], right: &[u8]) -> bool {
        if self.ignore_case {
            left.eq_ignore_ascii_case(right)
        } else {
            left == right
        }
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.pattern.len()
    }
}

/// Parses a bare string as `exact`, or a single-predicate table
pub(crate) fn string_match_value(value: Value, field: &str) -> mlua::Result<StringMatch> {
    match value {
        Value::String(_) => StringMatch::exact(string_value(value, field)?)
            .ok_or_else(|| schema_error(format!("{field} must not be empty"))),
        Value::Table(table) => parse_table(table, field),
        value => Err(schema_error(format!(
            "{field} must be a string or a pattern table, got {}",
            value.type_name()
        ))),
    }
}

fn parse_table(table: mlua::Table, field: &str) -> mlua::Result<StringMatch> {
    let mut predicate = None;
    let mut ignore_case = false;

    for_each_field(table, field, |key, value| {
        if key == "ignore_case" {
            ignore_case = boolean_value(value, &format!("{field} ignore_case"))?;
            return Ok(());
        }
        let Some(kind) = StringPredicate::parse(&key) else {
            return Err(schema_error(format!("unknown {field} pattern key `{key}`")));
        };
        if predicate.is_some() {
            return Err(schema_error(format!(
                "{field} must name exactly one of exact, prefix, suffix, or contains"
            )));
        }
        predicate = Some((kind, string_value(value, &format!("{field} {key}"))?));
        Ok(())
    })?;

    let (kind, pattern) = predicate.ok_or_else(|| {
        schema_error(format!(
            "{field} must name exactly one of exact, prefix, suffix, or contains"
        ))
    })?;
    StringMatch::new(kind, pattern, ignore_case)
        .ok_or_else(|| schema_error(format!("{field} pattern must not be empty")))
}

#[cfg(test)]
mod tests {
    use super::{StringMatch, StringPredicate};

    fn matcher(predicate: StringPredicate, pattern: &str, ignore_case: bool) -> StringMatch {
        StringMatch::new(predicate, pattern.to_owned(), ignore_case)
            .unwrap_or_else(|| panic!("`{pattern}` should build a matcher"))
    }

    #[test]
    fn predicates_hold_at_their_boundaries() {
        let exact = matcher(StringPredicate::Exact, "firefox", false);
        assert!(exact.matches("firefox"));
        assert!(!exact.matches("Firefox"));
        assert!(!exact.matches("firefoxx"));
        assert!(!exact.matches("firefo"));
        assert!(!exact.matches(""));

        let prefix = matcher(StringPredicate::Prefix, "org.mozilla.", false);
        assert!(prefix.matches("org.mozilla.firefox"));
        assert!(prefix.matches("org.mozilla."));
        assert!(!prefix.matches("org.mozilla"));
        assert!(!prefix.matches("com.org.mozilla."));

        let suffix = matcher(StringPredicate::Suffix, "-notifications", false);
        assert!(suffix.matches("mako-notifications"));
        assert!(suffix.matches("-notifications"));
        assert!(!suffix.matches("-notification"));
        assert!(!suffix.matches("-notifications "));

        let contains = matcher(StringPredicate::Contains, "Picture-in-Picture", false);
        assert!(contains.matches("Picture-in-Picture"));
        assert!(contains.matches("Firefox - Picture-in-Picture (2)"));
        assert!(!contains.matches("Picture in Picture"));
        // A pattern longer than the subject can never match
        assert!(!contains.matches("Picture-in-Pictur"));
        assert!(!contains.matches(""));
    }

    #[test]
    fn ignore_case_folds_ascii_only() {
        let prefix = matcher(StringPredicate::Prefix, "Org.Mozilla.", true);
        assert!(prefix.matches("org.MOZILLA.firefox"));
        assert!(!matcher(StringPredicate::Prefix, "Org.Mozilla.", false).matches("org.mozilla.f"));

        // Non-ASCII is compared verbatim while the ASCII around it folds, so
        // a match never varies with the session locale
        let turkish = matcher(StringPredicate::Exact, "İstanbul", true);
        assert!(turkish.matches("İSTANBUL"));
        assert!(!turkish.matches("istanbul"));
        assert!(!matcher(StringPredicate::Exact, "Straße", true).matches("STRASSE"));
    }

    #[test]
    fn byte_search_cannot_match_inside_a_multibyte_sequence() {
        // "é" is 0xC3 0xA9 and "©" is 0xC2 0xA9: they share their trailing
        // byte, and UTF-8 self-synchronization is what keeps them apart
        let contains = matcher(StringPredicate::Contains, "©", false);
        assert!(!contains.matches("café"));
        assert!(contains.matches("caf©"));
    }

    #[test]
    fn an_empty_pattern_is_rejected_rather_than_matching_everything() {
        assert!(StringMatch::new(StringPredicate::Contains, String::new(), false).is_none());
        assert!(StringMatch::exact(String::new()).is_none());
    }
}
