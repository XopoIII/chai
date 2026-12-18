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
/// `Some(false)` means the archive is the separate Antigravity app rather
/// than the IDE; `None` means its header could not be read.
pub(crate) fn has_ide_entry(path: &Path) -> Option<bool> {
    let header = read_header(path).ok()?;
    Some(
        IDE_ENTRIES
            .iter()
            .any(|name| entry(&header, name).is_some()),
    )
}

/// Reads only the archive header and `package.json` to find the app version.
pub(crate) fn package_version(path: &Path) -> Option<String> {
    let header = read_header(path).ok()?;
    let length = usize::try_from(std::fs::metadata(path).ok()?.len()).ok()?;
    let (_, payload) = {
        let mut file = File::open(path).ok()?;
        read_prefix(&mut file, length).ok()?
    };
    let package = entry(&header, "package.json")?;
    let range = content_range(package, payload, length).ok()?;
    if range.len() > MAX_PACKAGE {
        return None;
    }
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(range.start as u64)).ok()?;
    let mut bytes = vec![0_u8; range.len()];
    file.read_exact(&mut bytes).ok()?;
    let parsed = json::parse(&bytes).ok()?;
    parsed
        .get("version")
        .and_then(Json::as_str)
        .map(str::to_owned)
}

/// JavaScript entries of an in-memory ASAR archive, with integrity markers.
pub(crate) fn ide_scripts(data: &[u8]) -> Result<Vec<Script>, String> {
    let archive = archive(data)?;
    let mut scripts = BTreeMap::new();
    for name in IDE_ENTRIES {
        let Some(value) = entry(&archive.header, name) else {
            continue;
        };
        let range = content_range(value, archive.payload, data.len())?;
        scripts.insert(
            name.to_owned(),
            Script {
                name: name.to_owned(),
                range,
                integrity: value.has("integrity"),
            },
        );
    }
    Ok(scripts.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(js: &[u8], integrity: bool, package: &str) -> Vec<u8> {
        let mut script = format!("{{\"size\":{},\"offset\":\"0\"", js.len());
        if integrity {
            script.push_str(",\"integrity\":{\"hash\":\"example\"}");
        }
        script.push('}');
        let package_size = package.len();
        let offset = js.len();
        let package_node = format!("{{\"size\":{package_size},\"offset\":\"{offset}\"}}");
        let header = format!(
            "{{\"files\":{{\"package.json\":{package_node},\"out\":{{\"files\":{{\"main.js\":{script}}}}}}}}}"
        );
        let header_bytes = header.as_bytes();
        let padded = header_bytes.len().div_ceil(4) * 4;
        let header_size = 8 + padded;
        let mut data = Vec::new();
        for value in [
            4_u32,
            header_size as u32,
            (header_size - 4) as u32,
            header_bytes.len() as u32,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(header_bytes);
        data.resize(8 + header_size, 0);
        data.extend_from_slice(js);
        data.extend_from_slice(package.as_bytes());
        data
    }

    #[test]
    fn reads_the_package_version_from_the_header() {
        let dir = std::env::temp_dir().join(format!("chai-asar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("app.asar");
        let data = fixture(b"// main", false, "{\"version\":\"2.41.0\"}");
        std::fs::write(&path, data).expect("fixture");
        assert_eq!(package_version(&path).as_deref(), Some("2.41.0"));
        assert_eq!(has_ide_entry(&path), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ide_scripts_report_ranges_and_integrity() {
        let data = fixture(
            b"resetIsTierGCPTos(), this.isGoogleInternal",
            true,
            "{\"version\":\"2.41.0\"}",
        );
        let scripts = ide_scripts(&data).expect("scripts");
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0].name, "out/main.js");
        assert!(scripts[0].integrity);
        assert_eq!(
            &data[scripts[0].range.clone()],
            b"resetIsTierGCPTos(), this.isGoogleInternal"
        );
    }

    #[test]
    #[ignore = "official fixture; run scripts/verify-upstream-artifacts.py"]
    fn official_app_archive_matches_its_pinned_version() {
        let Some(path) = std::env::var_os("CHAI_APP_ASAR_FIXTURE") else {
            assert!(
                std::env::var_os("CHAI_REQUIRE_FIXTURES").is_none(),
                "CHAI_APP_ASAR_FIXTURE is missing"
            );
            return;
        };
        let path = Path::new(&path);
        assert_eq!(has_ide_entry(path), Some(false));
        let expected = std::env::var("CHAI_APP_VERSION").expect("CHAI_APP_VERSION");
        assert_eq!(package_version(path).as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn invalid_archives_are_rejected() {
        assert!(ide_scripts(b"too short").is_err());
        assert!(has_ide_entry(Path::new("/does/not/exist")).is_none());
        assert!(json::parse(b"{\"a\":}").is_err());
    }
}
