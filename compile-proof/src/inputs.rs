//! Read the selected original source before restore. A FIFO may block in
//! either open or read. Only the caller owns the temporary fixture.
use crate::{
    Result,
    policy::{self, Encoding},
};
use std::{
    fs::{File, TryLockError},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

pub fn wait<T>(results: &mpsc::Receiver<T>, interrupted: &AtomicUsize) -> Result<T> {
    loop {
        if interrupted.load(Ordering::SeqCst) != 0 {
            // The caller removes scratch and propagates the signal. Joining
            // a thread blocked in open would prevent that termination.
            return Err(io::Error::from(io::ErrorKind::Interrupted).into());
        }
        match results.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => return Ok(result),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

pub fn source(path: PathBuf, interrupted: &AtomicUsize) -> Result<String> {
    let (report, results) = mpsc::channel();
    let worker = std::thread::Builder::new().spawn(move || {
        let _ = report.send(read(&path));
    })?;
    let result = wait(&results, interrupted)?;
    worker.join().map_err(|_| "fixture read panicked")?;
    Ok(decode(&result?))
}

fn read(path: &Path) -> std::result::Result<Vec<u8>, String> {
    let read_bytes = || -> io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        // The original Unix reader attempts a nonblocking shared lock.
        // Filesystems without advisory locking still permit a read.
        if let Err(TryLockError::WouldBlock) = file.try_lock_shared() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read_bytes().map_err(|e| {
        let path = path.display();
        match e.kind() {
            io::ErrorKind::NotFound => format!("Could not find file '{path}'."),
            io::ErrorKind::IsADirectory | io::ErrorKind::PermissionDenied =>
                format!("Access to the path '{path}' is denied."),
            io::ErrorKind::WouldBlock =>
                format!("The process cannot access the file '{path}' because it is being used by another process."),
            _ if e.raw_os_error() == Some(libc::ELOOP) =>
                format!("Too many levels of symbolic links : '{path}'"),
            _ => format!("{e} : '{path}'"),
        }
    })
}

// Same decoding rules as admission-selftest's governance policy reader.
// Signature selection is shared with the production Verus checks.
fn decode(bytes: &[u8]) -> String {
    let encoding = policy::encoding(bytes);
    match encoding {
        Encoding::Utf32Be | Encoding::Utf32Le => bytes[4..]
            .chunks(4)
            .map(|chunk| {
                let Ok(unit) = chunk.try_into() else {
                    return char::REPLACEMENT_CHARACTER;
                };
                let code = if matches!(encoding, Encoding::Utf32Be) {
                    u32::from_be_bytes(unit)
                } else {
                    u32::from_le_bytes(unit)
                };
                char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
            })
            .collect(),
        Encoding::Utf16Be | Encoding::Utf16Le => {
            let (units, remainder) = bytes[2..].as_chunks::<2>();
            let mut text = String::from_utf16_lossy(
                &units
                    .iter()
                    .map(|&unit| {
                        if matches!(encoding, Encoding::Utf16Be) {
                            u16::from_be_bytes(unit)
                        } else {
                            u16::from_le_bytes(unit)
                        }
                    })
                    .collect::<Vec<_>>(),
            );
            if !remainder.is_empty() {
                text.push(char::REPLACEMENT_CHARACTER);
            }
            text
        }
        Encoding::Utf8Bom => String::from_utf8_lossy(&bytes[3..]).into_owned(),
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn malformed_units_do_not_drop_neighbors_or_move_rows() {
        for data in [
            &[0xff, 0xfe, 0, 0xd8, 10, 0, 1][..],
            &[0xfe, 0xff, 0xd8, 0, 0, 10, 1][..],
            &[0xff, 0xfe, 0, 0, 0, 0, 17, 0, 10, 0, 0, 0, 1][..],
            &[0, 0, 0xfe, 0xff, 0, 17, 0, 0, 0, 0, 0, 10, 1][..],
            &[0xff, 10, 0xff][..],
        ] {
            assert_eq!(decode(data), "\u{fffd}\n\u{fffd}");
        }
        assert_eq!(decode(b""), "");
        assert_eq!(decode(&[255, 254]), "");
        assert_eq!(decode(&[255, 254, 0]), "\u{fffd}");
    }
}
