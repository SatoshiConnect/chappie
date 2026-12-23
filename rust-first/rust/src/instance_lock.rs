//! Advisory single-instance lock for local CHAPPIE sessions.
//!
//! On Unix the lock is a non-blocking `flock` on the lock file. On Windows it
//! is an exclusive-share open of the lock file. The lock is held for the whole
//! session lifetime and released on drop. This is a cooperative lock:
//! unrelated processes that ignore it can still access the database.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    AlreadyRunning,
    Io(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::AlreadyRunning => write!(f, "another session holds the lock"),
            LockError::Io(msg) => write!(f, "{}", msg),
        }
    }
}

impl std::error::Error for LockError {}

#[cfg(unix)]
mod imp {
    use super::LockError;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub struct InstanceLock {
        fd: Option<i32>,
    }

    impl InstanceLock {
        pub fn acquire(path: &Path) -> Result<Self, LockError> {
            let c_path = CString::new(path.as_os_str().as_bytes())
                .map_err(|_| LockError::Io("invalid lock path".to_string()))?;
            let flags = libc::O_CREAT | libc::O_RDWR | libc::O_NOFOLLOW | libc::O_CLOEXEC;
            let fd = unsafe { libc::open(c_path.as_ptr(), flags, 0o600) };
            if fd < 0 {
                return Err(LockError::Io(std::io::Error::last_os_error().to_string()));
            }
            unsafe {
                libc::fchmod(fd, 0o600);
            }
            let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                unsafe {
                    libc::close(fd);
                }
                if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                    || err.raw_os_error() == Some(libc::EAGAIN)
                {
                    return Err(LockError::AlreadyRunning);
                }
                return Err(LockError::Io(err.to_string()));
            }
            Ok(Self { fd: Some(fd) })
        }
    }

    impl Drop for InstanceLock {
        fn drop(&mut self) {
            if let Some(fd) = self.fd.take() {
                unsafe {
                    libc::flock(fd, libc::LOCK_UN);
                    libc::close(fd);
                }
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::LockError;
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;

    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;

    pub struct InstanceLock {
        file: Option<File>,
    }

    impl InstanceLock {
        pub fn acquire(path: &Path) -> Result<Self, LockError> {
            // share_mode(0) denies read/write/delete sharing while the handle
            // is open, so a second process cannot open the same lock file.
            let opened = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .share_mode(0)
                .open(path);
            match opened {
                Ok(file) => Ok(Self { file: Some(file) }),
                Err(err) => {
                    let code = err.raw_os_error().unwrap_or(0);
                    if code == ERROR_SHARING_VIOLATION || code == ERROR_LOCK_VIOLATION {
                        Err(LockError::AlreadyRunning)
                    } else {
                        Err(LockError::Io(err.to_string()))
                    }
                }
            }
        }
    }

    impl Drop for InstanceLock {
        fn drop(&mut self) {
            self.file.take();
        }
    }
}

pub use imp::InstanceLock;
