//! files clients pass in, whose reads must not hold up the event loop

use std::{
    fs::File,
    io::{self, ErrorKind},
    os::fd::OwnedFd,
    sync::{
        Arc, LazyLock, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use rustix::fs::fcntl_get_seals;
use tracing::warn;

/// the longest one file may hold up the event loop
const READ_WAIT: Duration = Duration::from_millis(100);
/// over time, all files together may take one part in this many of the event loop
const WAIT_SHARE: u32 = 20;

static READER: LazyLock<Reader> = LazyLock::new(Reader::start);

type Job = Box<dyn FnOnce() + Send>;

struct Reader {
    jobs: Sender<Job>,
    busy: Arc<AtomicBool>,
    /// recent waiting that has not faded yet, and when it was last counted
    waited: Mutex<(Duration, Instant)>,
}

/// runs `read` on a file a client passed in. A file in memory is read here. Any other can
/// wait on a stalled file system or a pipe, whatever its flags say, so a thread reads and
/// closes it while this waits briefly. A file that needs longer is refused, and so are
/// those that come while the thread is stuck or after too much recent waiting
pub(in crate::protocol) fn read_client_file<T: Send + 'static>(
    file: File,
    read: impl FnOnce(File) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    // only files in memory have seals, and asking never reaches a file system
    if fcntl_get_seals(&file).is_ok() {
        return read(file);
    }
    READER.read(file, read)
}

/// gives back a file whose contents are going to be mapped. Reading a mapped page cannot be
/// given up, so the file has to be in memory or on a local disk. A FUSE or network file
/// system could stall the compositor for as long as it likes
#[cfg(target_os = "linux")]
pub(in crate::protocol) fn mappable_client_file(fd: OwnedFd) -> io::Result<OwnedFd> {
    if fcntl_get_seals(&fd).is_ok() {
        return Ok(fd);
    }
    read_client_file(File::from(fd), |file| {
        if on_local_disk(&file)? {
            Ok(file.into())
        } else {
            Err(io::Error::new(
                ErrorKind::Unsupported,
                "it is neither in memory nor on a local disk",
            ))
        }
    })
}

/// an overlay is not in the list, because its layers can be on FUSE
#[cfg(target_os = "linux")]
fn on_local_disk(file: &File) -> io::Result<bool> {
    const LOCAL: [u32; 7] = [
        0xef53,      // ext2, ext3 and ext4
        0x9123_683e, // btrfs
        0x5846_5342, // XFS
        0xf2f5_2010, // F2FS
        0x2fc1_2fc1, // ZFS
        0xca45_1a4e, // bcachefs
        0x8584_58f6, // ramfs, which has no seals
    ];
    Ok(LOCAL.contains(&(rustix::fs::fstatfs(file)?.f_type as u32)))
}

/// shortcut: FreeBSD accepts every file system, until fusefs and NFS matter there
#[cfg(not(target_os = "linux"))]
pub(in crate::protocol) fn mappable_client_file(fd: OwnedFd) -> io::Result<OwnedFd> {
    Ok(fd)
}

impl Reader {
    fn start() -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        // without the thread every job is dropped, which refuses its file
        if let Err(error) = thread::Builder::new()
            .name("sweets-client-file".to_owned())
            .spawn(move || queue.into_iter().for_each(|job| job()))
        {
            warn!(%error, "cannot start the client file reader");
        }
        Self {
            jobs,
            busy: Arc::new(AtomicBool::new(false)),
            waited: Mutex::new((Duration::ZERO, Instant::now())),
        }
    }

    fn read<T: Send + 'static>(
        &self,
        file: File,
        read: impl FnOnce(File) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let mut waited = self.waited.lock().unwrap_or_else(PoisonError::into_inner);
        let begin = Instant::now();
        let recent = waited
            .0
            .saturating_sub(begin.duration_since(waited.1) / WAIT_SHARE);
        if recent >= READ_WAIT || self.busy.load(Ordering::Acquire) {
            // closing can wait on the file system as well
            let _ = self.jobs.send(Box::new(move || drop(file)));
            return Err(io::Error::new(
                ErrorKind::ResourceBusy,
                "earlier client files took too long",
            ));
        }
        self.busy.store(true, Ordering::Release);
        let busy = Arc::clone(&self.busy);
        let (send, receive) = mpsc::sync_channel(1);
        let _ = self.jobs.send(Box::new(move || {
            let result = read(file);
            busy.store(false, Ordering::Release);
            let _ = send.send(result);
        }));
        let result = receive.recv_timeout(READ_WAIT).unwrap_or_else(|_| {
            Err(io::Error::new(
                ErrorKind::TimedOut,
                "the file could not be read in time",
            ))
        });
        let end = Instant::now();
        *waited = (recent + end.duration_since(begin), end);
        result
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        io::{ErrorKind, PipeReader, Read, Write},
        os::fd::OwnedFd,
        time::{Duration, Instant},
    };

    use super::{Reader, read_client_file};

    /// does not wait for the end, which another test's new child can hold back
    fn five_bytes(mut file: File) -> std::io::Result<[u8; 5]> {
        let mut bytes = [0; 5];
        file.read_exact(&mut bytes).map(|()| bytes)
    }

    fn ready_pipe() -> File {
        let (reader, mut writer) = std::io::pipe().expect("pipe");
        writer.write_all(b"ready").expect("written");
        file(reader)
    }

    fn file(reader: PipeReader) -> File {
        File::from(OwnedFd::from(reader))
    }

    /// allows for a busy machine
    fn reads_again(reader: &Reader) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            reader.waited.lock().expect("waits").0 = Duration::ZERO;
            if let Ok(bytes) = reader.read(ready_pipe(), five_bytes) {
                return bytes == *b"ready";
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    #[test]
    fn a_stuck_client_file_costs_one_short_wait() {
        let reader = Reader::start();
        assert!(reads_again(&reader));

        reader.waited.lock().expect("waits").0 = Duration::ZERO;
        let (stuck, writer) = std::io::pipe().expect("pipe");
        let begin = Instant::now();
        let error = reader.read(file(stuck), five_bytes).expect_err("no data");
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert!(begin.elapsed() < Duration::from_secs(2));

        // the thread is still stuck, however long ago the wait was
        reader.waited.lock().expect("waits").0 = Duration::ZERO;
        let error = reader
            .read(ready_pipe(), five_bytes)
            .expect_err("still stuck");
        assert_eq!(error.kind(), ErrorKind::ResourceBusy);

        drop(writer);
        assert!(reads_again(&reader));
    }

    #[test]
    fn slow_client_files_together_get_a_small_share_of_the_event_loop() {
        let reader = Reader::start();
        let begin = Instant::now();
        let mut refused = 0;
        for _ in 0..50 {
            let slow = reader.read(ready_pipe(), |file| {
                std::thread::sleep(Duration::from_millis(40));
                five_bytes(file)
            });
            refused += usize::from(slow.is_err());
        }
        assert!(refused >= 40, "only {refused} of 50 were refused");
        assert!(begin.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_file_in_memory_is_read_in_place() {
        let mut memory = File::from(
            rustix::fs::memfd_create("test", rustix::fs::MemfdFlags::CLOEXEC).expect("memfd"),
        );
        memory.write_all(b"ready").expect("written");
        let caller = std::thread::current().id();
        let reader = read_client_file(memory, |_| Ok(std::thread::current().id()));
        assert_eq!(reader.expect("read"), caller);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_to_map_must_be_in_memory_or_on_a_local_disk() {
        let memory = rustix::fs::memfd_create("test", rustix::fs::MemfdFlags::CLOEXEC);
        assert!(super::mappable_client_file(memory.expect("memfd")).is_ok());
        let elsewhere = File::open("/proc/self/status").expect("a file on procfs");
        let error = super::mappable_client_file(elsewhere.into()).expect_err("refused");
        // a busy machine can also run out of time, which refuses the file as well
        assert!(matches!(
            error.kind(),
            ErrorKind::Unsupported | ErrorKind::TimedOut
        ));
    }
}
