use super::{Bundle, Result};
use crate::source_entry::{self, changed};
use std::{
    fs::{self, File, Permissions},
    io::{self, Read},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::{Builder, TempDir};

const PROVENANCE: &str = ".provenance.json";
pub(super) const MATERIALS: &str = ".materials.zip";
pub(super) const SUFFIXES: [&str; 5] = ["", ".sha256", ".input.attestation", PROVENANCE, MATERIALS];

/// Keep the same files alive through provenance, loading and verification.
/// Use `finish` with the consumer result to propagate disposal failures.
#[derive(Debug)]
pub(super) struct Captured {
    directory: TempDir,
    report_path: PathBuf,
}

pub(super) fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_owned();
    value.push(suffix);
    value.into()
}

pub(super) fn file_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !(m.is_dir() || m.is_symlink() && path.is_dir()))
}

/// A single read or a lazy archive owns the shared lock.
#[derive(Debug)]
pub(super) struct SharedFile(File);

impl SharedFile {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        file.try_lock_shared().map_err(io::Error::from)?;
        Ok(Self(file))
    }

    pub(super) fn file(&mut self) -> &mut File {
        &mut self.0
    }

    pub(super) fn read(path: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        Self::open(path)?.file().read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

impl Drop for SharedFile {
    fn drop(&mut self) {
        // A concurrent fork can keep a duplicate open until exec. Release
        // the lock when this operation ends, even on a failed copy.
        let _ = self.0.unlock();
    }
}

pub(super) fn read_error(path: &Path, error: io::Error) -> String {
    if error.kind() == io::ErrorKind::WouldBlock {
        format!(
            "The process cannot access the file '{}' because it is being used by another process.",
            path.display()
        )
    } else {
        source_entry::read_error(path, error)
    }
}

fn file_error(path: &Path, error: io::Error) -> String {
    let name = path.display();
    match error.kind() {
        io::ErrorKind::AlreadyExists if path.is_dir() => {
            format!("The target file '{name}' is a directory, not a file.")
        }
        io::ErrorKind::AlreadyExists => format!("The file '{name}' already exists."),
        io::ErrorKind::InvalidFilename => format!(
            "The path '{name}' is too long, or a component of the specified path is too long."
        ),
        _ if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) => {
            format!("Too many levels of symbolic links : '{name}'")
        }
        _ => read_error(path, error),
    }
}

// Guid.NewGuid().ToString("N") is visible in the verifier path and diagnostics.
fn directory_name() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(format!(
        "stratalint-report-consumer-{:032x}",
        u128::from_be_bytes(bytes)
    ))
}

impl Bundle<'_> {
    pub(super) fn capture(&self) -> Result<Captured> {
        Captured::capture_in(self.path, &std::env::temp_dir())
    }
}

impl Captured {
    fn capture_in(source: &Path, temp: &Path) -> Result<Self> {
        let name = directory_name()?;
        let root = changed::full_path(temp)?;
        let work = root.join(&name);
        if !root.exists() {
            fs::create_dir_all(&root).map_err(|e| file_error(&work, e))?;
        }
        let directory = Builder::new()
            .prefix(&name)
            .rand_bytes(0)
            .permissions(Permissions::from_mode(0o777))
            .tempdir_in(root)
            .map_err(|e| file_error(&work, e))?;
        // Path.Combine keeps the spelling passed to the verifier. File APIs
        // resolve it to a full path before opening a file or reporting errors.
        let mut report_path = temp.join(name);
        if !source.as_os_str().as_encoded_bytes().ends_with(b"/")
            && let Some(name) = source.file_name()
        {
            report_path.push(name);
        }
        let captured = Self {
            directory,
            report_path,
        };
        for suffix in SUFFIXES {
            let from = append_suffix(source, suffix);
            // File.Exists skips directories (including directory links), but
            // a dangling link reaches File.Copy and fails on the source path.
            if file_exists(&from)
                && let Err(error) = captured.copy(&from, suffix)
            {
                return captured.finish(Err(error));
            }
        }
        Ok(captured)
    }

    fn copy(&self, from: &Path, suffix: &str) -> Result<()> {
        let mut source = SharedFile::open(from).map_err(|e| file_error(from, e))?;
        let input = source.file();
        let mode = input
            .metadata()
            .map_err(|e| file_error(from, e))?
            .permissions()
            .mode()
            & 0o777;
        let to = changed::full_path(&append_suffix(self.path(), suffix))?;
        let mut output = File::options()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&to)
            .map_err(|e| file_error(&to, e))?;
        io::copy(input, &mut output).map_err(|e| file_error(&to, e))?;
        output
            .set_permissions(Permissions::from_mode(mode))
            .map_err(|e| file_error(&to, e))
    }

    pub(super) fn path(&self) -> &Path {
        &self.report_path
    }

    pub(super) fn provenance(&self) -> Result<Vec<u8>> {
        let path = changed::full_path(&append_suffix(self.path(), PROVENANCE))?;
        SharedFile::read(&path).map_err(|e| file_error(&path, e))
    }

    pub(super) fn close(self) -> Result<()> {
        // Dispose deletes only the capture directory. An empty basename places
        // literal suffixes beside it, outside the recursive deletion.
        let directory = self.directory.keep();
        if directory.is_dir() {
            fs::remove_dir_all(&directory).map_err(|e| file_error(&directory, e))?;
        }
        Ok(())
    }

    pub(super) fn finish<T>(self, result: Result<T>) -> Result<T> {
        self.close().and(result)
    }
}

#[cfg(test)]
mod tests;
