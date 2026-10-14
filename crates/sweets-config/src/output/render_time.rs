/// milliseconds reserved for native composition before the predicted vblank
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaxRenderTime(u16);

impl MaxRenderTime {
    /// accepts integer budgets from 1 through 1000 milliseconds
    pub fn new(milliseconds: u16) -> Option<Self> {
        (1..=1000)
            .contains(&milliseconds)
            .then_some(Self(milliseconds))
    }

    pub fn milliseconds(self) -> u16 {
        self.0
    }
}
