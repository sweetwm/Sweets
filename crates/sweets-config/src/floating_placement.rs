/// placement of ordinary floating windows without an explicit opening position
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FloatingPlacement {
    /// center in the destination work area
    #[default]
    Center,
    /// offset from exposed floating corners, falling back to center at an edge
    Cascade,
}

impl FloatingPlacement {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "center" => Some(Self::Center),
            "cascade" => Some(Self::Cascade),
            _ => None,
        }
    }
}
