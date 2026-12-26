//! Darwin observations for our unreaped, direct launcher child only.
use super::{Forwarding, OutputRoute, RollForward};
use std::{io, mem::size_of, ptr};

// XNU bsd/sys/proc_info.h, proc_fileinfo followed by pipe_info.
#[repr(C)]
struct PipeInfo {
    file: [u64; 3],
    stat: libc::vinfo_stat,
    handle: u64,
    peer: u64,
    status: i32,
    reserved: i32,
}

fn pipe(pid: i32, fd: i32) -> io::Result<PipeInfo> {
    const PROC_PIDFDPIPEINFO: i32 = 6;
    let mut info = std::mem::MaybeUninit::<PipeInfo>::zeroed();
    let len = size_of::<PipeInfo>() as i32;
    // SAFETY: the buffer has the complete size of Darwin's pipe_fdinfo.
    let n =
        unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDPIPEINFO, info.as_mut_ptr().cast(), len) };
    if n != len {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the full structure was returned and contains only integers.
    Ok(unsafe { info.assume_init() })
}

pub(super) fn working_directory(pid: u32) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;

    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let len = size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: query only our live child into the matching libproc structure.
    let n = unsafe {
        libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            len,
        )
    };
    if n != len {
        return None;
    }
    // SAFETY: libproc returned the complete integer/byte structure.
    let info = unsafe { info.assume_init() };
    let path = info.pvi_cdir.vip_path.as_flattened();
    let end = path.iter().position(|&byte| byte == 0)?;
    let bytes: Vec<_> = path[..end].iter().map(|&byte| byte as u8).collect();
    Some(std::ffi::OsStr::from_bytes(&bytes).into())
}

impl Forwarding {
    pub(super) fn output_route(
        pid: u32,
        descriptor: i32,
        pipes: [i32; 2],
    ) -> io::Result<OutputRoute> {
        let out = pipe(std::process::id() as i32, pipes[0])?;
        let err = pipe(std::process::id() as i32, pipes[1])?;
        let target = pipe(pid as i32, descriptor)?;
        if out.handle == 0 || err.handle == 0 || target.peer == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(crate::policy::pipe_route(
            out.handle == target.peer,
            err.handle == target.peer,
        ))
    }

    pub(super) fn roll_forward(pid: u32) -> io::Result<RollForward> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
        let mut len = 0;
        // SAFETY: both calls use the same three-element MIB for our own
        // child. The first asks for the length, the second fills that buffer.
        let mut query = |buf, n: &mut usize| -> io::Result<()> {
            if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf, n, ptr::null_mut(), 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        };
        query(ptr::null_mut(), &mut len)?;
        if !(5..=super::LIMIT).contains(&len) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0u8; len];
        query(bytes.as_mut_ptr().cast(), &mut len)?;
        let data = bytes.get(..len).ok_or(io::ErrorKind::InvalidData)?;
        // KERN_PROCARGS2 starts with argc, the executable path, alignment
        // padding and argv. Omitted environment is not proof of unset keys.
        let (count, data) = data
            .split_first_chunk::<4>()
            .ok_or(io::ErrorKind::InvalidData)?;
        let argc = u32::from_ne_bytes(*count) as usize;
        let mut fields = data.split(|b| *b == 0).skip(1).skip_while(|s| s.is_empty());
        if argc != 3
            || fields.next().is_none()
            || fields.next() != Some(b"--list-runtimes".as_slice())
            || fields.next() != Some(super::probe_tag().as_bytes())
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut settings = RollForward::default();
        let first = fields
            .next()
            .filter(|f| !f.is_empty())
            .ok_or(io::ErrorKind::InvalidData)?;
        Self::setting(&mut settings, first);
        for entry in fields.take_while(|e| !e.is_empty()) {
            Self::setting(&mut settings, entry);
        }
        Ok(settings)
    }
}
