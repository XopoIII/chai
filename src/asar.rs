//! Bounded Electron ASAR metadata and script ranges.
//!
//! Antigravity's app and IDE ship their JavaScript inside `app.asar`. Reading
//! only the archive header gives the package version and tells whether an
//! archive is the separate app or an IDE. When an IDE gate has to be patched,
//! the same header maps its entry names to byte ranges without unpacking the
//! archive or changing its size.

mod json;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use json::Json;

const PREFIX_LEN: usize = 16;
/// ASAR header JSON is normally a few megabytes at most.
const MAX_HEADER: usize = 32 * 1024 * 1024;
/// A larger `package.json` is not an Antigravity package metadata file.
const MAX_PACKAGE: usize = 4 * 1024 * 1024;

/// Archive entries that hold the IDE main-process code.
pub(crate) const IDE_ENTRIES: [&str; 3] = [
    "out/main.js",
    "out/vs/code/electron-main/main.js",
    "main.js",
];

/// Marker that only the IDE tier gate script calls.
const IDE_ANCHOR: &[u8] = b"resetIsTierGCPTos()";

/// One JavaScript entry inside an ASAR archive.
#[derive(Debug, Clone)]
pub(crate) struct Script {
    pub(crate) name: String,
    pub(crate) range: Range<usize>,
    pub(crate) integrity: bool,
}

fn read_u32(prefix: &[u8], offset: usize) -> Result<u32, String> {
    let bytes: [u8; 4] = prefix
        .get(offset..offset + 4)
        .ok_or_else(|| "short ASAR prefix".to_owned())?
        .try_into()
        .map_err(|_| "short ASAR prefix".to_owned())?;
    Ok(u32::from_le_bytes(bytes))
}

/// Header JSON length and payload offset from the 16-byte prefix.
fn layout(prefix: &[u8], length: usize) -> Result<(usize, usize), String> {
    if read_u32(prefix, 0)? != 4 {
        return Err("invalid ASAR prefix".to_owned());
    }
    let payload = usize::try_from(read_u32(prefix, 4)?)
        .map_err(|_| "ASAR payload overflow".to_owned())?
        .checked_add(8)
        .ok_or_else(|| "ASAR payload overflow".to_owned())?;
    let json_len =
        usize::try_from(read_u32(prefix, 12)?).map_err(|_| "ASAR header overflow".to_owned())?;
    if json_len > MAX_HEADER || payload > length || PREFIX_LEN + json_len > payload {
        return Err("invalid ASAR header size".to_owned());
    }
    Ok((json_len, payload))
}

fn parse_header(bytes: &[u8]) -> Result<Json, String> {
    let header = json::parse(bytes)?;
    if !header.has("files") {
        return Err("ASAR header has no files table".to_owned());
    }
    Ok(header)
}

struct Archive {
    header: Json,
    payload: usize,
}

fn archive(data: &[u8]) -> Result<Archive, String> {
    let prefix = data
        .get(..PREFIX_LEN)
        .ok_or_else(|| "short ASAR archive".to_owned())?;
    let (json_len, payload) = layout(prefix, data.len())?;
    let header_bytes = data
        .get(PREFIX_LEN..PREFIX_LEN + json_len)
        .ok_or_else(|| "short ASAR header".to_owned())?;
    Ok(Archive {
        header: parse_header(header_bytes)?,
        payload,
    })
}

fn read_prefix(file: &mut File, length: usize) -> Result<(usize, usize), String> {
    let mut prefix = [0_u8; PREFIX_LEN];
    file.read_exact(&mut prefix)
        .map_err(|_| "cannot read ASAR prefix".to_owned())?;
    layout(&prefix, length)
}

fn read_header(path: &Path) -> Result<Json, String> {
    let mut file =
        File::open(path).map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let length = usize::try_from(
        file.metadata()
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?
            .len(),
    )
    .map_err(|_| "ASAR file is too large".to_owned())?;
    let (json_len, _) = read_prefix(&mut file, length)?;
    let mut bytes = vec![0_u8; json_len];
    file.read_exact(&mut bytes)
        .map_err(|_| "cannot read ASAR header".to_owned())?;
    parse_header(&bytes)
}

fn entry<'a>(header: &'a Json, path: &str) -> Option<&'a Json> {
    let mut value = header;
    for component in path.split('/') {
        value = value.get("files")?.get(component)?;
    }
    Some(value)
}

fn content_range(entry: &Json, payload: usize, length: usize) -> Result<Range<usize>, String> {
    if entry.get("unpacked").and_then(Json::as_bool) == Some(true) || entry.has("link") {
        return Err("ASAR entry is unpacked or a link".to_owned());
    }
    let offset = entry
        .get("offset")
        .and_then(Json::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| "ASAR entry has no offset".to_owned())?;
    let size = entry
        .get("size")
        .and_then(Json::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| "ASAR entry has no size".to_owned())?;
    let start = payload
        .checked_add(offset)
        .ok_or_else(|| "ASAR offset overflow".to_owned())?;
    let end = start
        .checked_add(size)
        .filter(|end| *end <= length)
        .ok_or_else(|| "ASAR entry is outside the archive".to_owned())?;
    Ok(start..end)
}

/// True when the archive is readable and contains an IDE main-process entry.
///
/// Reads only the archive header and `package.json` to find the app version.
pub(crate) fn package_version(path: &Path) -> Option<String> {
    let header = read_header(path).ok()?;
    let package = read_package_json(path, &header)?;
    package
        .get("version")
        .and_then(Json::as_str)
        .map(str::to_owned)
}

/// Reads `package.json` from an archive on disk.
fn read_package_json(path: &Path, header: &Json) -> Option<Json> {
    let length = usize::try_from(std::fs::metadata(path).ok()?.len()).ok()?;
    let mut file = File::open(path).ok()?;
    let (_, payload) = read_prefix(&mut file, length).ok()?;
    let range = package_range(header, payload, length)?;
    file.seek(SeekFrom::Start(range.start as u64)).ok()?;
    let mut bytes = vec![0_u8; range.len()];
    file.read_exact(&mut bytes).ok()?;
    json::parse(&bytes).ok()
}

/// Reads `package.json` from an in-memory archive.
fn package_in_data(archive: &Archive, data: &[u8]) -> Option<Json> {
    let range = package_range(&archive.header, archive.payload, data.len())?;
    json::parse(data.get(range)?).ok()
}

fn package_range(header: &Json, payload: usize, length: usize) -> Option<Range<usize>> {
    let package = entry(header, "package.json")?;
    let range = content_range(package, payload, length).ok()?;
    (range.len() <= MAX_PACKAGE).then_some(range)
}

/// Normalizes a `package.json` `main` value into an ASAR entry path.
fn normalize_main(raw: &str) -> Option<String> {
    let mut path = raw.trim().replace('\\', "/");
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.to_owned();
    }
    if path.is_empty()
        || path.starts_with('/')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(path)
}

/// Candidate script names for a `package.json` `main` value.
fn main_candidates(main: String) -> Vec<String> {
    let mut candidates = vec![main.clone()];
    let has_script_ext = Path::new(&main)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["js", "cjs", "mjs"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        });
    if !has_script_ext {
        candidates.push(format!("{main}.js"));
    }
    candidates
}

/// Candidate script paths named by a loose `package.json` beside an app folder.
pub(crate) fn package_main_candidates(path: &Path) -> Vec<String> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if bytes.len() > MAX_PACKAGE {
        return Vec::new();
    }
    let Ok(parsed) = json::parse(&bytes) else {
        return Vec::new();
    };
    let Some(main) = parsed
        .get("main")
        .and_then(Json::as_str)
        .and_then(normalize_main)
    else {
        return Vec::new();
    };
    main_candidates(main)
}

/// Entry names to inspect: the package's `main` plus the known IDE scripts.
///
/// A layout change in Antigravity IDE should not make the gate invisible; the
/// dynamic entry is tried first while the fixed names stay as a fallback.
fn entry_names(header: &Json, package: Option<&Json>) -> Vec<String> {
    let mut names = dynamic_names(header, package);
    for name in IDE_ENTRIES {
        if !names.iter().any(|known| known == name) {
            names.push((*name).to_owned());
        }
    }
    names
}

/// Entries named by `package.json` `main`, when they exist in the archive.
fn dynamic_names(header: &Json, package: Option<&Json>) -> Vec<String> {
    let mut names = Vec::new();
    let Some(main) = package
        .and_then(|package| package.get("main").and_then(Json::as_str))
        .and_then(normalize_main)
    else {
        return names;
    };
    for candidate in main_candidates(main) {
        if entry(header, &candidate).is_some() && !names.contains(&candidate) {
            names.push(candidate);
        }
    }
    names
}

/// Reads one archive entry from disk, bounded by its declared size.
fn read_entry_bytes(path: &Path, header: &Json, name: &str) -> Option<Vec<u8>> {
    let length = usize::try_from(std::fs::metadata(path).ok()?.len()).ok()?;
    let mut file = File::open(path).ok()?;
    let (_, payload) = read_prefix(&mut file, length).ok()?;
    let value = entry(header, name)?;
    let range = content_range(value, payload, length).ok()?;
    file.seek(SeekFrom::Start(range.start as u64)).ok()?;
    let mut bytes = vec![0_u8; range.len()];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// `Some(false)` means the archive is the separate Antigravity app rather
/// than the IDE; `None` means its header could not be read.
pub(crate) fn has_ide_entry(path: &Path) -> Option<bool> {
    let header = read_header(path).ok()?;
    if IDE_ENTRIES
        .iter()
        .any(|name| entry(&header, name).is_some())
    {
        return Some(true);
    }
    let package = read_package_json(path, &header);
    let dynamic = dynamic_names(&header, package.as_ref());
    if dynamic.is_empty() {
        return Some(false);
    }
    // A non-standard main entry only marks an IDE archive when it carries the
    // tier gate call; the separate app also ships a `dist/main.js`.
    Some(dynamic.iter().any(|name| {
        read_entry_bytes(path, &header, name).is_some_and(|bytes| {
            bytes
                .windows(IDE_ANCHOR.len())
                .any(|window| window == IDE_ANCHOR)
        })
    }))
}

/// JavaScript entries of an in-memory ASAR archive, with integrity markers.
pub(crate) fn ide_scripts(data: &[u8]) -> Result<Vec<Script>, String> {
    let archive = archive(data)?;
    let package = package_in_data(&archive, data);
    let mut scripts = BTreeMap::new();
    for name in entry_names(&archive.header, package.as_ref()) {
        let Some(value) = entry(&archive.header, &name) else {
            continue;
        };
        let range = content_range(value, archive.payload, data.len())?;
        scripts.insert(
            name.clone(),
            Script {
                name,
                range,
                integrity: value.has("integrity"),
            },
        );
    }
    Ok(scripts.into_values().collect())
}

#[cfg(test)]
mod tests;
