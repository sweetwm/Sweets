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

#[cfg(target_os = "linux")]
use nix::fcntl::{FcntlArg, fcntl};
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

/// gives back a file that is safe to map, pass on and close on the event loop. All of that can
/// wait on the file system and cannot be given up, so it has to be a pipe, in memory or on
/// a local file system. FUSE or a network could stall the compositor for as long as it likes
pub(in crate::protocol) fn local_client_file(fd: OwnedFd) -> io::Result<OwnedFd> {
    if fcntl_get_seals(&fd).is_ok() || is_pipe(&fd) {
        return Ok(fd);
    }
    read_client_file(File::from(fd), |file| {
        if is_local(&file)? {
            Ok(file.into())
        } else {
            Err(io::Error::new(
                ErrorKind::Unsupported,
                "it is not on a local file system",
            ))
        }
    })
}

/// like the seals, a pipe's size is known without asking a file system
#[cfg(target_os = "linux")]
fn is_pipe(fd: &OwnedFd) -> bool {
    fcntl(fd, FcntlArg::F_GETPIPE_SZ).is_ok()
}

/// or a socket. Neither has a position, and asking for one never reaches a file system.
/// shortcut: this accepts a named pipe on NFS, whose close can wait for the server
#[cfg(target_os = "freebsd")]
fn is_pipe(fd: &OwnedFd) -> bool {
    rustix::fs::tell(fd) == Err(rustix::io::Errno::SPIPE)
}

/// an overlay is not in the list, because its layers can be on FUSE
#[cfg(target_os = "linux")]
fn is_local(file: &File) -> io::Result<bool> {
    const LOCAL: [u32; 10] = [
        0xef53,      // ext2, ext3 and ext4
        0x9123_683e, // btrfs
        0x5846_5342, // XFS
        0xf2f5_2010, // F2FS
        0x2fc1_2fc1, // ZFS
        0xca45_1a4e, // bcachefs
        0x8584_58f6, // ramfs, which has no seals
        0x0102_1994, // tmpfs, for devices such as /dev/null
        0x1cd1,      // terminals
        0x534f_434b, // sockets
    ];
    Ok(LOCAL.contains(&(rustix::fs::fstatfs(file)?.f_type as u32)))
}

#[cfg(target_os = "freebsd")]
fn is_local(file: &File) -> io::Result<bool> {
    Ok(is_local_mount(&rustix::fs::fstatfs(file)?))
}

/// the kernel never sets the flag for FUSE and NFS, nor for a nullfs or unionfs over them.
/// The `/dev` mounted at boot lacks it too, but `/dev/null` has to work
#[cfg(target_os = "freebsd")]
fn is_local_mount(mount: &rustix::fs::StatFs) -> bool {
    mount.f_flags & nix::libc::MNT_LOCAL != 0
        || mount
            .f_fstypename
            .map(|letter| letter as u8)
            .starts_with(b"devfs\0")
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

    #[test]
    fn a_pipe_or_a_file_in_memory_can_be_passed_on() {
        let memory = rustix::fs::memfd_create("test", rustix::fs::MemfdFlags::CLOEXEC);
        assert!(super::local_client_file(memory.expect("memfd")).is_ok());
        let (quiet, _writer) = std::io::pipe().expect("pipe");
        assert!(super::local_client_file(quiet.into()).is_ok());
    }

    #[cfg(target_os = "freebsd")]
    #[test]
    fn a_file_to_map_or_pass_on_must_be_local() {
        let null = File::open("/dev/null").expect("a device");
        assert!(super::is_local(&null).expect("its mount"));
        let program = File::open(std::env::current_exe().expect("path")).expect("a file on disk");
        let mut mount = rustix::fs::fstatfs(&program).expect("its mount");
        assert!(super::is_local_mount(&mount));
        // mounting FUSE or NFS takes root
        mount.f_flags &= !nix::libc::MNT_LOCAL;
        assert!(!super::is_local_mount(&mount));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_to_map_or_pass_on_must_be_local() {
        let elsewhere = File::open("/proc/self/status").expect("a file on procfs");
        let error = super::local_client_file(elsewhere.into()).expect_err("refused");
        // a busy machine can also run out of time, which refuses the file as well
        assert!(matches!(
            error.kind(),
            ErrorKind::Unsupported | ErrorKind::TimedOut
        ));
    }
}
