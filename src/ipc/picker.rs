use calloop::RegistrationToken;
use smithay::utils::{Logical, Rectangle, Serial, Transform};
use sweets_ipc::PickedWindow;

pub(crate) type PickOutputs = Vec<(String, Rectangle<i32, Logical>, f64, Transform, bool)>;

pub(crate) struct PendingPick {
    pub(crate) client: u64,
    pub(crate) request: u64,
    pub(crate) deadline: RegistrationToken,
    pub(crate) serial: Serial,
    pub(crate) outputs: PickOutputs,
    pub(crate) result: Option<PickedWindow>,
}
