//! macOS launch arbitration. A socket alone cannot distinguish a stale entry
//! from a second process which is still starting its listener.
use std::{
    fs::{self, DirBuilder, File, OpenOptions, TryLockError},
    io::{self, ErrorKind},
    os::fd::AsRawFd,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// The lock belongs to the private directory, independent of its contents.
pub struct Instance {
    lock: File,
    active: Arc<Mutex<bool>>,
}

pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
    directory: (u64, u64),
    active: Arc<Mutex<bool>>,
}

impl std::ops::Deref for Listener {
    type Target = UnixListener;
    fn deref(&self) -> &Self::Target {
        &self.socket
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop_listener();
    }
}

impl Instance {
    #[cfg(test)]
    pub(super) fn duplicate_for_test(&self) -> File {
        self.lock.try_clone().unwrap()
    }

    // A concurrently spawned child may still hold a duplicate descriptor
    // until exec. Explicitly release the shared lock before relaunch.
    fn stop_listener(&self) {
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }

    pub fn release(self) -> io::Result<()> {
        self.stop_listener();
        self.lock.unlock()
    }
}

#[cfg(target_os = "macos")]
fn instance_dir() -> io::Result<std::path::PathBuf> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    // Use Darwin's per-user directory, not the T (temporary) or C (cache)
    // variants. LaunchServices and a terminal may disagree on HOME/TMPDIR.
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: the buffer is writable for exactly the supplied byte count.
    let n = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if n == 0 {
        return Err(io::Error::last_os_error());
    }
    if n > buf.len() || buf[0] != b'/' || buf[n - 1] != 0 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid Darwin user directory",
        ));
    }
    Ok(Path::new(OsStr::from_bytes(&buf[..n - 1])).join("com.agent-hub.app"))
}

#[cfg(target_os = "macos")]
pub fn claim() -> io::Result<Option<(Instance, Listener)>> {
    // SAFETY: geteuid takes no arguments and has no preconditions.
    let uid = unsafe { libc::geteuid() };
    claim_in(&instance_dir()?, uid)
}

pub(super) fn claim_in(dir: &Path, uid: u32) -> io::Result<Option<(Instance, Listener)>> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let lock = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)?;
    let meta = lock.metadata()?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "unsafe instance directory",
        ));
    }
    let socket = dir.join("reopen.sock");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match lock.try_lock() {
            Ok(()) => {
                // Only the exclusive owner may clean up a crashed listener.
                match fs::symlink_metadata(&socket) {
                    Ok(meta) if meta.file_type().is_socket() => fs::remove_file(&socket)?,
                    Ok(_) => {
                        return Err(io::Error::new(
                            ErrorKind::AlreadyExists,
                            "unexpected file at reopen socket path",
                        ))
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                let listener = UnixListener::bind(&socket)?;
                let active = Arc::new(Mutex::new(true));
                let wakeups = Listener {
                    socket: listener,
                    path: socket,
                    directory: (meta.dev(), meta.ino()),
                    active: active.clone(),
                };
                return Ok(Some((Instance { lock, active }, wakeups)));
            }
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) => {}
        }

        // The owner can be between locking and binding. A connect is the
        // entire message. Retry election if it exited in the meantime.
        match UnixStream::connect(&socket) {
            Ok(_) => return Ok(None),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::Interrupted
                ) && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(20))
            }
            Err(e) => return Err(e),
        }
    }
}

impl Listener {
    // A removed socket does not release the directory lock. Repair its name
    // only while this process still owns the original private directory.
    fn wait(&mut self) -> io::Result<bool> {
        loop {
            let mut event = libc::pollfd {
                fd: self.socket.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: event describes one live socket, held throughout poll.
            let n = unsafe { libc::poll(&mut event, 1, 500) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if !*active {
                return Ok(false);
            }
            if n > 0 {
                if event.revents & libc::POLLIN != 0 {
                    return Ok(true);
                }
                return Err(io::Error::other("reopen listener unavailable"));
            }
            if matches!(fs::symlink_metadata(&self.path), Err(e) if e.kind()==ErrorKind::NotFound) {
                let meta = fs::symlink_metadata(self.path.parent().unwrap())?;
                if meta.is_dir()
                    && meta.mode() & 0o077 == 0
                    && (meta.dev(), meta.ino()) == self.directory
                {
                    // Bind never removes a path created concurrently.
                    self.socket = UnixListener::bind(&self.path)?;
                }
            }
        }
    }
}

/// Queued connections carry no payload. Never block the main event loop on I/O.
pub fn listen(
    mut listener: Listener,
    reopen: impl Fn() -> bool + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name("agent-hub-reopen".into())
        .spawn(move || loop {
            let request = match listener.wait() {
                Ok(false) => break,
                Ok(true) => listener.accept().map(|(stream, _)| stream),
                Err(error) => Err(error),
            };
            match request {
                Ok(stream) => {
                    drop(stream);
                    if !reopen() {
                        break;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    eprintln!("agent-hub: reopen listener failed: {e}");
                    thread::sleep(Duration::from_millis(100));
                }
            }
        })?;
    Ok(())
}
