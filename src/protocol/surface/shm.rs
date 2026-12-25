//! `wl_shm` in front of Smithay's, so that no buffer lives in a file that can stall

use smithay::{
    reexports::wayland_server::{
        Client, DataInit, DisplayHandle, New, Resource,
        protocol::wl_shm::{Error, Format, Request, WlShm},
    },
    wayland::{Dispatch2, GlobalData, GlobalDispatch2, shm::ShmState},
};
use tracing::warn;

use crate::protocol::{State, client_file::mappable_client_file};

#[derive(Debug)]
pub(in crate::protocol) struct CheckedShm;

pub(in crate::protocol) fn create_global(display: &DisplayHandle) -> ShmState {
    let shm = ShmState::new::<State>(display, []);
    // requests on Smithay's own global map the file unchecked
    display.remove_global::<State>(shm.global());
    display.create_global::<State, WlShm, _>(2, CheckedShm);
    shm
}

impl GlobalDispatch2<WlShm, State> for CheckedShm {
    fn bind(
        &self,
        state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<WlShm>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let shm = data_init.init(resource, CheckedShm);
        let required = [Format::Argb8888, Format::Xrgb8888];
        for format in required.iter().chain(
            state
                .shm_formats
                .iter()
                .filter(|format| !required.contains(format)),
        ) {
            shm.format(*format);
        }
    }
}

impl Dispatch2<WlShm, State> for CheckedShm {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        shm: &WlShm,
        request: Request,
        display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let request = match request {
            Request::CreatePool { id, fd, size } => match mappable_client_file(fd) {
                Ok(fd) => Request::CreatePool { id, fd, size },
                Err(error) => {
                    warn!(%error, "refused a shared-memory pool");
                    shm.post_error(Error::InvalidFd, format!("cannot use this file: {error}"));
                    return;
                }
            },
            request => request,
        };
        Dispatch2::<WlShm, State>::request(
            &GlobalData,
            state,
            client,
            shm,
            request,
            display,
            data_init,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        sync::Arc,
    };

    use smithay::reexports::wayland_server::{Display, Resource};

    use super::{CheckedShm, Format, State, WlShm};

    #[test]
    fn the_only_shm_global_checks_files_and_tells_every_format_once() {
        let mut display = Display::<State>::new().expect("test Wayland display");
        let config = sweets_config::Config::default();
        let (_worker, loader, _results) =
            crate::cursor::CursorWorker::start().expect("test cursor worker");
        let cursor = crate::cursor::CursorThemeState::new(config.cursor(), loader);
        let mut state =
            State::new(&display.handle(), &config, cursor, None, false).expect("test state");
        state.advertise_shm_formats(vec![Format::Xrgb8888, Format::Xrgb2101010]);

        let (socket, mut peer) = UnixStream::pair().expect("test socket pair");
        peer.set_nonblocking(true).expect("nonblocking peer");
        let data = state.new_connection_data(&socket);
        let mut handle = display.handle();
        let client = handle
            .insert_client(socket, Arc::new(data))
            .expect("test client");
        let mut request = |words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
            peer.write_all(&bytes).expect("request written");
            display
                .dispatch_clients(&mut state)
                .expect("client requests");
            display.flush_clients().expect("client events");
            let mut events = Vec::new();
            let _ = peer.read_to_end(&mut events);
            events
        };

        // wl_display.get_registry, whose events carry a name before each interface
        let globals = request(&[1, 12 << 16 | 1, 2]);
        let interface = b"wl_shm\0";
        let found: Vec<usize> = (0..globals.len())
            .filter(|at| globals[*at..].starts_with(interface))
            .collect();
        assert_eq!(found.len(), 1, "one wl_shm global");
        let name = globals[found[0] - 8..found[0] - 4]
            .try_into()
            .expect("global name");
        let text = |at: usize| u32::from_ne_bytes(interface_word(at));
        let formats = request(&[
            2,
            32 << 16,
            u32::from_ne_bytes(name),
            7,
            text(0),
            text(4),
            1,
            3,
        ]);

        let shm = client
            .object_from_protocol_id::<WlShm>(&handle, 3)
            .expect("bound wl_shm");
        assert!(shm.data::<CheckedShm>().is_some());
        let told: Vec<u32> = formats
            .as_chunks::<12>()
            .0
            .iter()
            .map(|event| u32::from_ne_bytes(event[8..].try_into().expect("format")))
            .collect();
        assert_eq!(
            told,
            [Format::Argb8888, Format::Xrgb8888, Format::Xrgb2101010].map(u32::from)
        );
    }

    fn interface_word(at: usize) -> [u8; 4] {
        b"wl_shm\0\0"[at..at + 4].try_into().expect("word")
    }
}
