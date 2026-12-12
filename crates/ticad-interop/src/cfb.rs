//! Compound File Binary (OLE2) container reader, used for Altium PcbDoc and PcbLib files.
//!
//! Every length, offset, and sector index is bounds-checked and every chain/tree walk
//! is cycle-checked so untrusted or truncated files never panic or over-allocate.

use std::collections::BTreeMap;
use std::fmt;

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const HEADER_SIZE: usize = 512;
const DIR_ENTRY_SIZE: usize = 128;
const NOSTREAM: u32 = 0xFFFF_FFFF;
const MAXREGSECT: u32 = 0xFFFF_FFFA;

/// Errors returned by [`CfbFile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfbError {
    TooShort,
    InvalidMagic,
    InvalidByteOrder(u16),
    UnsupportedVersion(u16),
    InvalidSectorShift { major: u16, shift: u16 },
    InvalidMiniSectorShift(u16),
    OutOfBoundsSector(u32),
    CycleInChain,
    InvalidDirectoryEntry,
    StreamNotFound(String),
    StreamSizeExceedsFile { size: u64, file_len: usize },
}

impl fmt::Display for CfbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "CFB file is shorter than 512-byte header"),
            Self::InvalidMagic => write!(f, "invalid CFB magic signature"),
            Self::InvalidByteOrder(v) => write!(f, "invalid CFB byte order: 0x{v:04x}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported CFB major version: {v}"),
            Self::InvalidSectorShift { major, shift } => {
                write!(f, "invalid CFB sector shift {shift} for version {major}")
            }
            Self::InvalidMiniSectorShift(s) => write!(f, "invalid CFB mini-sector shift: {s}"),
            Self::OutOfBoundsSector(s) => write!(f, "CFB sector index out of bounds: {s}"),
            Self::CycleInChain => write!(f, "cycle detected in CFB sector chain or directory"),
            Self::InvalidDirectoryEntry => write!(f, "invalid CFB directory entry"),
            Self::StreamNotFound(p) => write!(f, "CFB stream not found: {p}"),
            Self::StreamSizeExceedsFile { size, file_len } => {
                write!(f, "CFB stream size {size} exceeds file length {file_len}")
            }
        }
    }
}

impl std::error::Error for CfbError {}

/// Directory entry type in a CFB container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirEntryType {
    Empty,
    Storage,
    Stream,
    Root,
}

/// Parsed CFB directory entry.
#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    pub entry_type: DirEntryType,
    pub left_sibling: u32,
    pub right_sibling: u32,
    pub child: u32,
    pub start_sector: u32,
    pub stream_size: u64,
}

/// Read-only view over an in-memory Compound File Binary (OLE2) container.
pub struct CfbFile<'a> {
    data: &'a [u8],
    sector_size: usize,
    mini_sector_size: usize,
    mini_stream_cutoff: u64,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini_stream: Vec<u8>,
    entries: Vec<DirEntry>,
    streams_by_path: BTreeMap<String, usize>,
    storages: Vec<String>,
}

impl<'a> CfbFile<'a> {
    /// Parse a CFB container from raw bytes, validating header, FAT, MiniFAT, and directory.
    pub fn parse(data: &'a [u8]) -> Result<Self, CfbError> {
        if data.len() < HEADER_SIZE {
            return Err(CfbError::TooShort);
        }
        if data[..8] != CFB_MAGIC {
            return Err(CfbError::InvalidMagic);
        }

        let major_version = read_u16(data, 0x1A)?;
        let byte_order = read_u16(data, 0x1C)?;
        if byte_order != 0xFFFE {
            return Err(CfbError::InvalidByteOrder(byte_order));
        }

        let sector_shift = read_u16(data, 0x1E)?;
        let expected_shift = match major_version {
            3 => 9,
            4 => 12,
            _ => return Err(CfbError::UnsupportedVersion(major_version)),
        };
        if sector_shift != expected_shift {
            return Err(CfbError::InvalidSectorShift {
                major: major_version,
                shift: sector_shift,
            });
        }
        let sector_size = 1usize << sector_shift;

        let mini_shift = read_u16(data, 0x20)?;
        if mini_shift != 6 {
            return Err(CfbError::InvalidMiniSectorShift(mini_shift));
        }
        let mini_sector_size = 1usize << mini_shift;

        let first_dir_sector = read_u32(data, 0x30)?;
        let mini_stream_cutoff = read_u32(data, 0x38)? as u64;
        let first_mini_fat_sector = read_u32(data, 0x3C)?;
        let num_mini_fat_sectors = read_u32(data, 0x40)?;
        let first_difat_sector = read_u32(data, 0x44)?;
        let num_difat_sectors = read_u32(data, 0x48)?;

        let max_sectors = data.len().saturating_sub(HEADER_SIZE) / sector_size;
        let entries_per_sector = sector_size / 4;

        // Collect FAT sector indices from header DIFAT (109 entries) + extra DIFAT chain.
        let mut fat_sectors = Vec::new();
        for i in 0..109 {
            let s = read_u32(data, 0x4C + i * 4)?;
            if s > MAXREGSECT {
                break;
            }
            fat_sectors.push(s);
        }

        if first_difat_sector <= MAXREGSECT && num_difat_sectors > 0 {
            let mut cur = first_difat_sector;
            let mut visited = 0usize;
            let max_difat = (num_difat_sectors as usize).min(max_sectors);
            while cur <= MAXREGSECT {
                if visited >= max_difat {
                    return Err(CfbError::CycleInChain);
                }
                visited += 1;
                let sec = sector_slice(data, sector_size, cur, max_sectors)?;
                let count = entries_per_sector - 1;
                for i in 0..count {
                    let s = read_u32(sec, i * 4)?;
                    if s <= MAXREGSECT {
                        fat_sectors.push(s);
                    }
                }
                cur = read_u32(sec, count * 4)?;
            }
        }

        if fat_sectors.len() > max_sectors {
            return Err(CfbError::OutOfBoundsSector(fat_sectors.len() as u32));
        }

        let mut fat = Vec::with_capacity(fat_sectors.len().saturating_mul(entries_per_sector));
        for &s in &fat_sectors {
            let sec = sector_slice(data, sector_size, s, max_sectors)?;
            for i in 0..entries_per_sector {
                fat.push(read_u32(sec, i * 4)?);
            }
        }

        // Read directory stream.
        let dir_bytes = read_fat_chain(data, sector_size, &fat, first_dir_sector, data.len())?;
        if dir_bytes.len() < DIR_ENTRY_SIZE {
            return Err(CfbError::InvalidDirectoryEntry);
        }

        let num_entries = dir_bytes.len() / DIR_ENTRY_SIZE;
        let mut entries = Vec::with_capacity(num_entries);
        for i in 0..num_entries {
            let raw = &dir_bytes[i * DIR_ENTRY_SIZE..(i + 1) * DIR_ENTRY_SIZE];
            entries.push(parse_dir_entry(raw, major_version)?);
        }

        if entries.is_empty() || entries[0].entry_type != DirEntryType::Root {
            return Err(CfbError::InvalidDirectoryEntry);
        }

        // Read MiniStream from Root Entry if present.
        let root = &entries[0];
        let mini_stream = if root.stream_size == 0 || root.start_sector > MAXREGSECT {
            Vec::new()
        } else {
            let limit = root.stream_size.min(data.len() as u64) as usize;
            let mut buf = read_fat_chain(data, sector_size, &fat, root.start_sector, limit)?;
            buf.truncate(limit);
            buf
        };

        // Read MiniFAT chain if present.
        let mini_fat = if first_mini_fat_sector <= MAXREGSECT && num_mini_fat_sectors > 0 {
            let limit = (num_mini_fat_sectors as usize)
                .min(max_sectors)
                .saturating_mul(sector_size);
            let mf_bytes = read_fat_chain(data, sector_size, &fat, first_mini_fat_sector, limit)?;
            let mut mf = Vec::with_capacity(mf_bytes.len() / 4);
            for chunk in mf_bytes.as_chunks::<4>().0 {
                mf.push(u32::from_le_bytes(*chunk));
            }
            mf
        } else {
            Vec::new()
        };

        // Build path index by walking the directory red-black trees.
        let mut streams_by_path = BTreeMap::new();
        let mut storages = Vec::new();
        let mut visited_nodes = vec![false; entries.len()];
        if root.child != NOSTREAM {
            walk_dir_tree(
                &entries,
                root.child,
                "",
                &mut visited_nodes,
                &mut streams_by_path,
                &mut storages,
            )?;
        }

        Ok(Self {
            data,
            sector_size,
            mini_sector_size,
            mini_stream_cutoff,
            fat,
            mini_fat,
            mini_stream,
            entries,
            streams_by_path,
            storages,
        })
    }

    /// All parsed directory entries.
    pub fn entries(&self) -> &[DirEntry] {
        &self.entries
    }

    /// All storage paths in the container (e.g. `"Board6"`, `"Pads6"`).
    pub fn storages(&self) -> &[String] {
        &self.storages
    }

    /// All stream paths in the container (e.g. `"Board6/Data"`, `"Pads6/Header"`).
    pub fn stream_paths(&self) -> impl Iterator<Item = &str> {
        self.streams_by_path.keys().map(String::as_str)
    }

    /// Rename the top-level storage `from` (and the streams in it) to `to`, so that files
    /// which name their storages differently can be read with the usual names. Does nothing
    /// when `from` does not exist or `to` already does.
    pub fn rename_storage(&mut self, from: &str, to: &str) {
        if !self.storages.iter().any(|s| s == from) || self.storages.iter().any(|s| s == to) {
            return;
        }
        for s in &mut self.storages {
            if s == from {
                *s = to.to_owned();
            }
        }
        let prefix = format!("{from}/");
        let moved: Vec<String> = self.streams_by_path.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        for k in moved {
            if let Some(idx) = self.streams_by_path.remove(&k) {
                self.streams_by_path.insert(format!("{to}/{}", &k[prefix.len()..]), idx);
            }
        }
    }

    /// Return `true` if a stream exists at `path` (leading `/` is optional).
    pub fn stream_exists(&self, path: &str) -> bool {
        let norm = path.trim_start_matches('/');
        self.streams_by_path.contains_key(norm)
    }

    /// Read the full contents of the stream at `path` (leading `/` is optional).
    pub fn read_stream(&self, path: &str) -> Result<Vec<u8>, CfbError> {
        let norm = path.trim_start_matches('/');
        let &idx = self
            .streams_by_path
            .get(norm)
            .ok_or_else(|| CfbError::StreamNotFound(norm.to_owned()))?;
        let entry = &self.entries[idx];

        if entry.stream_size == 0 || entry.start_sector > MAXREGSECT {
            return Ok(Vec::new());
        }
        if entry.stream_size > self.data.len() as u64 {
            return Err(CfbError::StreamSizeExceedsFile {
                size: entry.stream_size,
                file_len: self.data.len(),
            });
        }
        let target_len = entry.stream_size as usize;

        let mut bytes = if entry.stream_size < self.mini_stream_cutoff {
            self.read_mini_fat_chain(entry.start_sector, target_len)?
        } else {
            read_fat_chain(
                self.data,
                self.sector_size,
                &self.fat,
                entry.start_sector,
                target_len,
            )?
        };
        if bytes.len() < target_len {
            return Err(CfbError::TooShort);
        }
        bytes.truncate(target_len);
        Ok(bytes)
    }

    fn read_mini_fat_chain(&self, start: u32, max_bytes: usize) -> Result<Vec<u8>, CfbError> {
        let max_mini_sectors = self.mini_stream.len() / self.mini_sector_size;
        let mut out = Vec::with_capacity(max_bytes.min(self.mini_stream.len()));
        let mut cur = start;
        let mut steps = 0usize;
        let max_steps = self.mini_fat.len().min(max_mini_sectors).saturating_add(1);

        while cur <= MAXREGSECT && out.len() < max_bytes {
            if steps >= max_steps {
                return Err(CfbError::CycleInChain);
            }
            steps += 1;
            let idx = cur as usize;
            if idx >= max_mini_sectors || idx >= self.mini_fat.len() {
                return Err(CfbError::OutOfBoundsSector(cur));
            }
            let off = idx * self.mini_sector_size;
            let end = off + self.mini_sector_size;
            out.extend_from_slice(&self.mini_stream[off..end]);
            cur = self.mini_fat[idx];
        }
        Ok(out)
    }
}

fn read_u16(buf: &[u8], offset: usize) -> Result<u16, CfbError> {
    let bytes = buf
        .get(offset..offset + 2)
        .ok_or(CfbError::TooShort)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(buf: &[u8], offset: usize) -> Result<u32, CfbError> {
    let bytes = buf
        .get(offset..offset + 4)
        .ok_or(CfbError::TooShort)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn sector_slice(
    data: &[u8],
    sector_size: usize,
    sector: u32,
    max_sectors: usize,
) -> Result<&[u8], CfbError> {
    let idx = sector as usize;
    if idx >= max_sectors {
        return Err(CfbError::OutOfBoundsSector(sector));
    }
    let start = HEADER_SIZE
        .checked_add(idx.checked_mul(sector_size).ok_or(CfbError::OutOfBoundsSector(sector))?)
        .ok_or(CfbError::OutOfBoundsSector(sector))?;
    let end = start
        .checked_add(sector_size)
        .ok_or(CfbError::OutOfBoundsSector(sector))?;
    data.get(start..end).ok_or(CfbError::OutOfBoundsSector(sector))
}

fn read_fat_chain(
    data: &[u8],
    sector_size: usize,
    fat: &[u32],
    start: u32,
    max_bytes: usize,
) -> Result<Vec<u8>, CfbError> {
    let max_sectors = data.len().saturating_sub(HEADER_SIZE) / sector_size;
    let mut out = Vec::new();
    let mut cur = start;
    let mut steps = 0usize;
    let max_steps = fat.len().min(max_sectors).saturating_add(1);

    while cur <= MAXREGSECT && out.len() < max_bytes {
        if steps >= max_steps {
            return Err(CfbError::CycleInChain);
        }
        steps += 1;
        let idx = cur as usize;
        if idx >= fat.len() {
            return Err(CfbError::OutOfBoundsSector(cur));
        }
        let sec = sector_slice(data, sector_size, cur, max_sectors)?;
        out.extend_from_slice(sec);
        cur = fat[idx];
    }
    Ok(out)
}

fn parse_dir_entry(raw: &[u8], major_version: u16) -> Result<DirEntry, CfbError> {
    if raw.len() < DIR_ENTRY_SIZE {
        return Err(CfbError::InvalidDirectoryEntry);
    }
    let name_len = u16::from_le_bytes([raw[64], raw[65]]) as usize;
    let entry_type = match raw[66] {
        0 => DirEntryType::Empty,
        1 => DirEntryType::Storage,
        2 => DirEntryType::Stream,
        5 => DirEntryType::Root,
        _ => return Err(CfbError::InvalidDirectoryEntry),
    };

    let name = if entry_type == DirEntryType::Empty || name_len < 2 {
        String::new()
    } else {
        if name_len > 64 || !name_len.is_multiple_of(2) {
            return Err(CfbError::InvalidDirectoryEntry);
        }
        let byte_len = name_len.saturating_sub(2);
        let units: Vec<u16> = raw[..byte_len]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    };

    let left_sibling = read_u32(raw, 68)?;
    let right_sibling = read_u32(raw, 72)?;
    let child = read_u32(raw, 76)?;
    let start_sector = read_u32(raw, 116)?;
    let raw_size = u64::from_le_bytes([
        raw[120], raw[121], raw[122], raw[123], raw[124], raw[125], raw[126], raw[127],
    ]);
    let stream_size = if major_version == 3 {
        raw_size & 0xFFFF_FFFF
    } else {
        raw_size
    };

    Ok(DirEntry {
        name,
        entry_type,
        left_sibling,
        right_sibling,
        child,
        start_sector,
        stream_size,
    })
}

fn walk_dir_tree(
    entries: &[DirEntry],
    node_id: u32,
    prefix: &str,
    visited: &mut [bool],
    streams: &mut BTreeMap<String, usize>,
    storages: &mut Vec<String>,
) -> Result<(), CfbError> {
    // Iterative stack to avoid recursion blowup on deep/malicious trees.
    let mut stack = vec![node_id];
    while let Some(nid) = stack.pop() {
        if nid == NOSTREAM {
            continue;
        }
        let idx = nid as usize;
        if idx >= entries.len() {
            return Err(CfbError::InvalidDirectoryEntry);
        }
        if visited[idx] {
            return Err(CfbError::CycleInChain);
        }
        visited[idx] = true;

        let ent = &entries[idx];
        if ent.left_sibling != NOSTREAM {
            stack.push(ent.left_sibling);
        }
        if ent.right_sibling != NOSTREAM {
            stack.push(ent.right_sibling);
        }

        let full_path = if prefix.is_empty() {
            ent.name.clone()
        } else {
            format!("{prefix}/{}", ent.name)
        };

        match ent.entry_type {
            DirEntryType::Stream => {
                streams.insert(full_path, idx);
            }
            DirEntryType::Storage => {
                storages.push(full_path.clone());
                if ent.child != NOSTREAM {
                    walk_dir_tree(entries, ent.child, &full_path, visited, streams, storages)?;
                }
            }
            DirEntryType::Root | DirEntryType::Empty => {}
        }
    }
    Ok(())
}
