use super::State;

pub(crate) mod background_effect;
mod commit;
pub(in crate::protocol) mod compatibility;
pub(crate) mod deferred_commit;
pub(in crate::protocol) mod dmabuf;
pub(in crate::protocol) mod explicit_sync;
pub(in crate::protocol) mod shm;
pub(in crate::protocol) mod state;
pub(in crate::protocol) mod timing;
