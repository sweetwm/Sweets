mod activity;
pub(crate) mod client;
mod connection;
mod delivery;
mod events;
pub(crate) mod picker;
mod replay;
mod server;

pub(crate) use connection::{ConnectionRead, IpcConnection};
pub(crate) use events::{
    ObservationFailureTransition, ObservedRevisions, ObservedState, ObservedStatus, ObservedWindow,
    ObservedWindowMetadata,
};
pub(crate) use server::IpcServer;
