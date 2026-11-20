//! reads `_NET_WM_ICON` from a second connection to Sweets' XWayland

use std::sync::Arc;

use calloop::{LoopHandle, RegistrationToken, channel::Event as ChannelEvent};
use smithay::{
    reexports::x11rb::{
        COPY_DEPTH_FROM_PARENT, NONE,
        connection::Connection,
        protocol::{
            Event,
            xproto::{
                AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt,
                CreateWindowAux, EventMask, PropertyNotifyEvent, Window, WindowClass,
            },
        },
        rust_connection::RustConnection,
    },
    utils::x11rb::X11Source,
};
use tracing::{debug, warn};

use crate::shell::{IconAdmission, IconBudget, ViewIcon, ViewIconBuffer, ViewIconPixels};

use super::State;

/// longest `_NET_WM_ICON` this reads, in 32-bit words. Every icon the retention
/// policy can keep fits far inside it; the bound exists so a client cannot make
/// the compositor allocate without limit.
const MAX_PROPERTY_WORDS: u32 = 256 * 1024;
/// refuses an image whose declared dimensions cannot describe real pixels
const MAX_IMAGE_EDGE: u32 = 1024;
/// bounds the parse itself, independently of how many images are retained
const MAX_IMAGES: usize = 64;

/// An auxiliary connection for icons and polite close messages.
pub(super) struct X11IconReader {
    connection: Arc<RustConnection>,
    icon_atom: u32,
    protocols_atom: u32,
    delete_atom: u32,
    token: RegistrationToken,
}

impl X11IconReader {
    /// connects to `display`, registers its events, and returns a reader.
    ///
    /// the connection handshake is a round trip to a local process Sweets just
    /// spawned, on the same path Smithay's own window manager takes; events
    /// afterwards arrive through `X11Source`'s reader thread, so no later read
    /// blocks the event loop.
    pub(super) fn connect(display: u32, handle: &LoopHandle<'static, State>) -> Option<Self> {
        let target = format!(":{display}");
        let (connection, screen) = RustConnection::connect(Some(&target))
            .map_err(|error| warn!(%error, display = %target, "icon reader could not connect"))
            .ok()?;
        let connection = Arc::new(connection);
        let (icon_atom, close_atom, close_window) = prepare(&connection, screen)
            .map_err(|error| warn!(%error, display = %target, "icon reader could not initialize"))
            .ok()?;
        let (protocols_atom, delete_atom) = (|| {
            let protocols = connection.intern_atom(false, b"WM_PROTOCOLS")?;
            let delete = connection.intern_atom(false, b"WM_DELETE_WINDOW")?;
            Ok::<_, Box<dyn std::error::Error>>((protocols.reply()?.atom, delete.reply()?.atom))
        })()
        .map_err(
            |error| warn!(%error, display = %target, "could not resolve X11 window protocol atoms"),
        )
        .ok()?;
        let source = X11Source::new(Arc::clone(&connection), close_window, close_atom);
        let token = handle
            .insert_source(source, |event, (), state| {
                if let ChannelEvent::Msg(Event::PropertyNotify(event)) = event {
                    state.x11_icon_property_changed(&event);
                }
            })
            .map_err(|error| warn!(%error, "icon reader could not join the event loop"))
            .ok()?;
        debug!(display = %target, "watching X11 windows for _NET_WM_ICON");
        Some(Self {
            connection,
            icon_atom,
            protocols_atom,
            delete_atom,
            token,
        })
    }

    pub(super) fn remove(self, handle: &LoopHandle<'static, State>) {
        handle.remove(self.token);
    }

    pub(super) const fn owns(&self, atom: u32) -> bool {
        atom == self.icon_atom
    }

    fn request_close(
        &self,
        window: Window,
    ) -> Result<(), smithay::reexports::x11rb::errors::ConnectionError> {
        let event = ClientMessageEvent::new(
            32,
            window,
            self.protocols_atom,
            [self.delete_atom, 0, 0, 0, 0],
        );
        self.connection
            .send_event(false, window, EventMask::NO_EVENT, event)?;
        self.connection.flush()
    }

    /// selects property changes on one managed window. A window that has already
    /// disappeared simply fails here, which is ordinary.
    pub(super) fn watch(&self, window: Window) {
        let watched = self
            .connection
            .change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .map_err(|error| error.to_string())
            .and_then(|cookie| cookie.check().map_err(|error| error.to_string()));
        if let Err(error) = watched {
            debug!(error, window, "could not watch an X11 window's properties");
        }
    }

    /// reads and converts one window's `_NET_WM_ICON`.
    ///
    /// smithay's window manager blocks on property replies inside its own event
    /// handling, so this follows the established pattern in this stack: the
    /// reply comes from a local XWayland over a unix socket.
    pub(super) fn read(&self, window: Window) -> Option<ViewIcon> {
        let reply = self
            .connection
            .get_property(
                false,
                window,
                self.icon_atom,
                AtomEnum::CARDINAL,
                0,
                MAX_PROPERTY_WORDS,
            )
            .ok()?
            .reply()
            .ok()?;
        if reply.type_ == NONE {
            return None;
        }
        let words = reply.value32()?.collect::<Vec<_>>();
        if reply.bytes_after > 0 {
            debug!(
                window,
                remaining = reply.bytes_after,
                "read a truncated _NET_WM_ICON"
            );
        }
        ViewIcon::from_buffers(None, convert(window, &words))
    }
}

/// interns the atoms and creates the unmapped window `X11Source` wakes to exit
fn prepare(
    connection: &RustConnection,
    screen: usize,
) -> Result<(u32, u32, Window), Box<dyn std::error::Error>> {
    let icon_atom = connection
        .intern_atom(false, b"_NET_WM_ICON")?
        .reply()?
        .atom;
    let close_atom = connection
        .intern_atom(false, b"_SWEETS_ICON_READER_CLOSE")?
        .reply()?
        .atom;
    let root = connection
        .setup()
        .roots
        .get(screen)
        .ok_or("the X11 setup has no such screen")?
        .root;
    let close_window = connection.generate_id()?;
    connection
        .create_window(
            COPY_DEPTH_FROM_PARENT,
            close_window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            NONE,
            &CreateWindowAux::new(),
        )?
        .check()?;
    Ok((icon_atom, close_atom, close_window))
}

/// parses the concatenated images `_NET_WM_ICON` holds and converts the square ones the retention
/// policy admits.
fn convert(window: Window, words: &[u32]) -> Vec<ViewIconBuffer> {
    let mut images: Vec<(i32, &[u32])> = Vec::new();
    let mut rest = words;
    for _ in 0..MAX_IMAGES {
        let [width, height, pixels @ ..] = rest else {
            break;
        };
        let (Ok(area), Ok(edge)) = (
            usize::try_from(*width).and_then(|width| {
                usize::try_from(*height).map(|height| width.saturating_mul(height))
            }),
            i32::try_from(*width),
        ) else {
            break;
        };
        if *width == 0 || *width > MAX_IMAGE_EDGE || *height > MAX_IMAGE_EDGE || pixels.len() < area
        {
            break;
        }
        let (image, remainder) = pixels.split_at(area);
        rest = remainder;
        if width != height {
            debug!(window, width, height, "skipped a non-square X11 icon image");
            continue;
        }
        match images.iter_mut().find(|(existing, _)| *existing == edge) {
            Some(existing) => existing.1 = image,
            None => images.push((edge, image)),
        }
    }
    let mut budget = IconBudget::new();
    images
        .into_iter()
        .take(IconBudget::MAX_BUFFERS)
        .map(|(edge, image)| {
            let pixels = match budget.admit(edge) {
                IconAdmission::Convert => {
                    ViewIconPixels::Retained(rgba(image, premultiplied(image)))
                }
                IconAdmission::Oversized | IconAdmission::OverBudget => ViewIconPixels::TooLarge,
            };
            ViewIconBuffer::new(edge, 1, pixels)
        })
        .collect()
}

/// reports whether an image's words are already alpha-premultiplied.
fn premultiplied(image: &[u32]) -> bool {
    image.iter().all(|word| {
        let alpha = (word >> 24) & 0xFF;
        (word >> 16) & 0xFF <= alpha && (word >> 8) & 0xFF <= alpha && word & 0xFF <= alpha
    })
}

/// reorders `0xAARRGGBB` words into R, G, B, A bytes, folding in alpha when the
/// source is straight, because Sweets publishes one premultiplied format for
/// every window rather than one per window kind
fn rgba(image: &[u32], premultiplied: bool) -> Arc<[u8]> {
    let mut pixels = Vec::with_capacity(image.len() * 4);
    for word in image {
        let alpha = (word >> 24) as u8;
        let channel = |channel: u32| {
            let channel = channel & 0xFF;
            if premultiplied {
                channel as u8
            } else {
                ((channel * u32::from(alpha) + 127) / 255) as u8
            }
        };
        pixels.push(channel(word >> 16));
        pixels.push(channel(word >> 8));
        pixels.push(channel(*word));
        pixels.push(alpha);
    }
    pixels.into()
}

impl State {
    pub(crate) fn request_polite_x11_quit_close(&self, window: Window) {
        let Some(reader) = self.xwayland.icon_reader.as_ref() else {
            debug!(window, "polite X11 close unavailable during quit");
            return;
        };
        // Smithay's ordinary close falls back to destroying the window.
        if let Err(error) = reader.request_close(window) {
            debug!(%error, window, "polite X11 close could not be sent during quit");
        }
    }

    fn x11_icon_property_changed(&mut self, event: &PropertyNotifyEvent) {
        let Some(reader) = self.xwayland.icon_reader.as_ref() else {
            return;
        };
        if !reader.owns(event.atom) {
            return;
        }
        let icon = reader.read(event.window);
        self.set_x11_window_icon(event.window, icon);
    }

    /// watches one newly managed X11 window and adopts whatever icon it already
    /// declared, since any `PropertyNotify` it sent predates the selection
    pub(crate) fn x11_watch_icon(&mut self, window: Window) {
        let Some(reader) = self.xwayland.icon_reader.as_ref() else {
            return;
        };
        reader.watch(window);
        let icon = reader.read(window);
        self.set_x11_window_icon(window, icon);
    }
}
