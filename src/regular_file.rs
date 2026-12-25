use std::{
    fs::File,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

/// reads a whole small file. The opened handle is checked, not the path, and a FIFO or
/// device found there is refused instead of waited for
pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    let metadata = file.metadata()?;
    let refused = || io::Error::other(format!("not a regular file of at most {limit} bytes"));
    if !metadata.is_file() || metadata.len() > limit {
        return Err(refused());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(refused());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_small_regular_file_is_read_and_a_fifo_is_not_waited_for() {
        let directory =
            std::env::temp_dir().join(format!("sweets-regular-file-{}", std::process::id()));
        std::fs::create_dir(&directory).expect("private directory");
        let (file, fifo) = (directory.join("file"), directory.join("fifo"));
        std::fs::write(&file, b"four").expect("small file");
        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).expect("fifo");

        let whole = super::read(&file, 4);
        let too_long = super::read(&file, 3);
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(super::read(&fifo, 4).is_err()));
        let refused = receive.recv_timeout(std::time::Duration::from_secs(5));
        std::fs::remove_dir_all(&directory).expect("remove private directory");

        assert_eq!(whole.expect("a file at the limit"), b"four");
        assert!(too_long.is_err());
        assert_eq!(refused, Ok(true), "the FIFO must be refused at once");
    }
}
