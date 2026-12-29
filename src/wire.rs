//! Texts over a pipe: a 4-byte length, then UTF-8. And taking pipe ends
//! from the launcher: `take_pipes` waits for its next pair and gives whose
//! it is, the end to read from and the end to write to (none: the launcher
//! is gone).

use std::io::{self, Read, Write};

const MAX: usize = 4096;

pub fn send(w: &mut impl Write, text: &str) -> io::Result<()> {
    if text.len() > MAX {
        return Err(io::Error::other("text too long"));
    }
    let mut frame = (text.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(text.as_bytes());
    w.write_all(&frame)?;
    w.flush()
}

pub fn receive(r: &mut impl Read) -> io::Result<String> {
    let mut len = [0; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX {
        return Err(io::Error::other("text too long"));
    }
    let mut text = vec![0; len];
    r.read_exact(&mut text)?;
    String::from_utf8(text).map_err(io::Error::other)
}

pub use system::{from_launcher, take_pipes};

#[cfg(target_os = "macos")]
mod system {
    use std::fs::File;
    use std::io;
    use std::os::fd::{FromRawFd, OwnedFd, RawFd};

    pub fn from_launcher() -> bool {
        let mut kind: libc::c_int = 0;
        let mut len = size_of_val(&kind) as libc::socklen_t;
        // SAFETY: `kind` is writable for `len` bytes.
        unsafe { libc::getsockopt(0, libc::SOL_SOCKET, libc::SO_TYPE, (&raw mut kind).cast(), &mut len) == 0 }
    }

    pub fn take_pipes() -> io::Result<Option<(u8, File, File)>> {
        let mut tag = [0u8];
        let mut control = [0u64; 8];
        // SAFETY: `control` is aligned and as large as said; every pointer
        // outlives recvmsg. Descriptors the kernel put there are ours.
        unsafe {
            let mut iov = libc::iovec { iov_base: tag.as_mut_ptr().cast(), iov_len: 1 };
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = size_of_val(&control) as _;
            let n = libc::recvmsg(0, &mut msg, 0);
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Ok(None);
            }
            let c = libc::CMSG_FIRSTHDR(&msg);
            let two = libc::CMSG_LEN(2 * size_of::<RawFd>() as u32);
            if c.is_null() || (*c).cmsg_type != libc::SCM_RIGHTS || (*c).cmsg_len as u32 != two as u32 {
                return Err(io::Error::other("not two pipe ends"));
            }
            let mut fds: [RawFd; 2] = [0; 2];
            std::ptr::copy_nonoverlapping(libc::CMSG_DATA(c), fds.as_mut_ptr().cast(), size_of_val(&fds));
            let file = |fd| File::from(OwnedFd::from_raw_fd(fd));
            Ok(Some((tag[0], file(fds[0]), file(fds[1]))))
        }
    }
}

#[cfg(windows)]
mod system {
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};

    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};

    pub fn from_launcher() -> bool {
        // SAFETY: only asks what our own stdin is (none: not a pipe).
        unsafe { GetFileType(io::stdin().as_raw_handle()) == FILE_TYPE_PIPE }
    }

    /// The launcher has put the two handles into this process already and
    /// sends their numbers.
    pub fn take_pipes() -> io::Result<Option<(u8, File, File)>> {
        let mut m = [0u8; 17];
        if io::stdin().lock().read_exact(&mut m).is_err() {
            return Ok(None);
        }
        let file = |b: &[u8]| {
            let n = u64::from_le_bytes(b.try_into().expect("8 bytes"));
            // SAFETY: a handle duplicated into this process for us alone.
            unsafe { File::from_raw_handle(n as usize as _) }
        };
        Ok(Some((m[0], file(&m[1..9]), file(&m[9..17]))))
    }
}
