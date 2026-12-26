//! Inert ECMA-335 II.24 metadata for the selected assemblies.
//! The caller authenticates the input and its owner before either operation.
use super::{parse_metadata, pe_region};
use crate::policy;
use cildec::{
    BlobIndex, CliHeader, Metadata, StreamHeader, TableId,
    tables::{ColumnKind, ModuleRow, columns_of},
};

// BSJB, version 1.1, reserved zero, padded runtime version and zero flags.
// The stream count and directory follow. Do not copy opaque header bytes.
const HEADER: &[u8; 30] = b"BSJB\x01\0\x01\0\0\0\0\0\x0c\0\0\0v4.0.30319\0\0\0\0";

/// Read exactly the four contiguous streams produced by [extract_metadata].
/// No PE interpretation or search for a nested metadata signature is allowed.
pub fn metadata_only<'a>(bytes: &'a [u8], owner: &str) -> Result<Metadata<'a>, String> {
    Ok(validate(bytes, owner, None)?.0)
}

/// Project a managed PE to tables, names, GUIDs and blobs. Row IDs, heap
/// indices and signature bytes keep their original meaning. Method RVAs are
/// scalar table fields only. No referenced code or resource bytes are read.
pub fn extract_metadata(bytes: &[u8], owner: &str) -> Result<Vec<u8>, String> {
    let (region, cli) = pe_region(bytes)?;
    let (_, kept) = validate(region, owner, Some(cli))?;
    let mut offset = directory_size(&kept);
    let mut out = Vec::with_capacity(region.len());
    out.extend_from_slice(HEADER);
    out.extend_from_slice(&(kept.len() as u16).to_le_bytes());
    for stream in &kept {
        let start = u32::try_from(offset).map_err(|_| "Metadata offset overflow.")?;
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&stream.size.to_le_bytes());
        out.extend_from_slice(stream.name_bytes);
        out.resize((out.len() + 1).next_multiple_of(4), 0);
        offset += stream.data.len();
    }
    for stream in kept {
        out.extend_from_slice(stream.data);
    }
    Ok(out)
}

fn directory_size(streams: &[StreamHeader<'_>]) -> usize {
    HEADER.len()
        + 2
        + streams
            .iter()
            .map(|s| 8 + (s.name_bytes.len() + 1).next_multiple_of(4))
            .sum::<usize>()
}

fn validate<'a>(
    bytes: &'a [u8],
    owner: &str,
    cli: Option<CliHeader>,
) -> Result<(Metadata<'a>, Vec<StreamHeader<'a>>), String> {
    if owner.is_empty()
        || !bytes.starts_with(HEADER)
        || !matches!(bytes.get(30..32), Some([4 | 5, 0]))
    {
        return Err("Expected an assembly metadata root.".into());
    }
    let metadata = parse_metadata(bytes, owner)?;
    let streams = metadata.streams();
    let mut kept = Vec::with_capacity(4);
    let mut next = directory_size(streams);
    let mut cursor = HEADER.len() + 2;
    for (slot, s) in streams.iter().enumerate() {
        let keep = policy::metadata_stream(cli.is_some(), streams.len(), slot, s.name_bytes)
            .ok_or("Invalid assembly stream selection.")?;
        let name_end = cursor + 8 + s.name_bytes.len();
        cursor = (name_end + 1).next_multiple_of(4);
        if bytes[name_end..cursor].iter().any(|&b| b != 0) {
            return Err("Invalid stream name padding.".into());
        }
        next = policy::metadata_end(next, s.offset as usize, s.data.len(), bytes.len())
            .ok_or("Invalid assembly stream extent.")?;
        if keep {
            kept.push(*s);
        }
    }
    if next != bytes.len() {
        return Err("Unexpected data after assembly streams.".into());
    }
    validate_contents(&metadata, cli)?;
    Ok((metadata, kept))
}

fn validate_contents(md: &Metadata<'_>, cli: Option<CliHeader>) -> Result<(), String> {
    let tables = md.tables();
    let data = tables.data();
    // The issuers use the CLI 2.0 table schema. No portable PDB tables,
    // optional table payload or opaque trailer belongs in this projection.
    if !data.starts_with(&[0, 0, 0, 0, 2, 0])
        || !matches!(data[7], 1 | 10)
        || tables.heap_sizes() & !7 != 0
        || tables.valid_bits() >> 45 != 0
        || tables.row_count(TableId::Module) != 1
    {
        return Err("Unsupported assembly table header.".into());
    }
    let mut end = 0;
    for &id in TableId::ALL {
        let layout = tables.layout(id);
        end = end.max(layout.data_offset + layout.byte_size());
    }
    if data.len() - end > 4 || data[end..].iter().any(|&b| b != 0) {
        return Err("Invalid table stream padding.".into());
    }
    if let Some(cli) = cli {
        let start = cli.metadata.rva as u64;
        let limit = start + cli.metadata.size as u64;
        let resource = cli.resources.rva as u64;
        if cli.resources.size != 0
            && resource < limit
            && resource + cli.resources.size as u64 > start
        {
            return Err("Assembly resources overlap metadata.".into());
        }
        for rid in 1..=tables.row_count(TableId::MethodDef) {
            let rva = tables
                .raw_column(TableId::MethodDef, rid, 0)
                .map_err(|e| e.to_string())?;
            if (start..limit).contains(&u64::from(rva)) {
                return Err("Method body points into metadata.".into());
            }
        }
    }
    let module = tables.row::<ModuleRow>(1).map_err(|e| e.to_string())?;
    if md.guids().len() != 16 || module.mvid.0 != 1 || md.guids().data().iter().all(|&b| b == 0) {
        return Err("Expected a single module identifier.".into());
    }
    validate_heaps(md)
}

// cildec decodes heap entries lazily. Validate offsets before exposing any
// table, and reject hidden extra data even inside a declared stream.
fn validate_heaps(md: &Metadata<'_>) -> Result<(), String> {
    let names = std::str::from_utf8(md.strings().data()).map_err(|e| e.to_string())?;
    let blobs = md.blobs();
    if blobs.data().first() != Some(&0) {
        return Err("Invalid blob heap boundary.".into());
    }
    let mut strings = vec![false; names.len()];
    let mut referenced = vec![false; blobs.len()];
    let tables = md.tables();
    for &id in TableId::ALL {
        for (column, &kind) in columns_of(id).iter().enumerate() {
            if !matches!(
                kind,
                ColumnKind::String | ColumnKind::Blob | ColumnKind::Guid
            ) {
                continue;
            }
            for rid in 1..=tables.row_count(id) {
                let i = tables
                    .raw_column(id, rid, column)
                    .map_err(|e| e.to_string())? as usize;
                if i == 0 {
                    continue;
                }
                match kind {
                    ColumnKind::String if i < names.len() && names.is_char_boundary(i) => {
                        strings[i] = true
                    }
                    ColumnKind::Blob if i < blobs.len() => referenced[i] = true,
                    ColumnKind::Guid if i == 1 => (),
                    _ => return Err("Invalid assembly heap index.".into()),
                }
            }
        }
    }
    // A string index may also point at a shared suffix. Every complete
    // nonempty string still has a reference to its first byte.
    let mut start = 1;
    for name in names[1..].split_terminator('\0') {
        if name.is_empty() {
            break;
        }
        if !strings[start] {
            return Err("Unreferenced assembly string.".into());
        }
        start += name.len() + 1;
    }
    if names.len() - start > 3 || names.as_bytes()[start..].iter().any(|&b| b != 0) {
        return Err("Invalid string heap padding.".into());
    }
    let mut pos = 1;
    while pos < blobs.len() && blobs.data()[pos] != 0 {
        let (blob, size) = blobs
            .get_with_size(BlobIndex(pos as u32))
            .map_err(|e| e.to_string())?;
        let prefix = if blob.len() < 128 {
            1
        } else if blob.len() < 16384 {
            2
        } else {
            4
        };
        if size != prefix + blob.len() || !referenced[pos] {
            return Err("Invalid or unreferenced assembly blob.".into());
        }
        referenced[pos] = false;
        pos += size;
    }
    if referenced.contains(&true)
        || blobs.len() - pos > 3
        || blobs.data()[pos..].iter().any(|&b| b != 0)
    {
        return Err("Invalid blob offset or padding.".into());
    }
    Ok(())
}
