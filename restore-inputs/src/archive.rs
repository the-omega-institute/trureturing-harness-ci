//! Deterministic PAX records for the locked solution, including long project names.
use super::{Members, Result, blob};
use flate2::{Compression, write::GzEncoder};
use std::io::Write;
use tar::{Builder, EntryType, Header};

fn append(
    tar: &mut Builder<Vec<u8>>,
    name: &[u8],
    mode: u32,
    kind: EntryType,
    bytes: &[u8],
) -> Result<()> {
    let mut header = Header::new_ustar();
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_size(bytes.len() as u64);
    let ustar = header.as_ustar_mut().ok_or("expected ustar header")?;
    ustar.name[..name.len()].copy_from_slice(name);
    // POSIX checksum is six octal digits followed by NUL and space.
    header.set_cksum();
    let checksum = format!("{:06o}\0 ", header.cksum()?);
    header
        .as_ustar_mut()
        .ok_or("expected ustar header")?
        .cksum
        .copy_from_slice(checksum.as_bytes());
    tar.append(&header, bytes)?;
    Ok(())
}

pub(super) fn encode(members: &Members<'_>, mut batch: &[u8]) -> Result<Vec<u8>> {
    let mut tar = Builder::new(Vec::new());
    for (path, item) in members {
        let data = blob(&mut batch, item.oid)?;
        let name = path.as_bytes();
        if name.len() > 100 || !path.is_ascii() {
            let field = format!(" path={path}\n");
            let mut size = field.len() + 1;
            while size != field.len() + size.to_string().len() {
                size = field.len() + size.to_string().len();
            }
            append(
                &mut tar,
                b"././@PaxHeader",
                0,
                EntryType::XHeader,
                format!("{size}{field}").as_bytes(),
            )?;
        }
        append(
            &mut tar,
            &name[..name.len().min(100)],
            item.mode,
            EntryType::Regular,
            data,
        )?;
    }
    if !batch.is_empty() {
        return Err("trailing Git batch data".into());
    }
    let mut bytes = tar.into_inner()?;
    bytes.resize(bytes.len().next_multiple_of(10_240), 0);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&bytes)?;
    Ok(encoder.finish()?)
}
