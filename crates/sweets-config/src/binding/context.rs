/// where a pointer binding may run
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BindingContext {
    #[default]
    All,
    Desktop,
}

impl BindingContext {
    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Desktop => "desktop",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "all" => Some(Self::All),
            "desktop" => Some(Self::Desktop),
            _ => None,
        }
    }
}
