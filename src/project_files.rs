//! The same bounded text snapshot feeds validation, archive IO and catalog storage.
use crate::{MAX_BYTES, access::fingerprint, config};
use cap_std::fs::Dir;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) type Files = BTreeMap<String, String>;
const LIMIT: usize = 256 * 1024;
const MAX_FILES: usize = 64;
const LOCK: &str = "bis.lock";
const MANIFEST: &str = "bis.yaml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    format: u8,
    pub scenario: String,
    pub openapi: Option<String>,
    #[serde(default)]
    pub scripts: Vec<String>,
    #[serde(default)]
    pub fixtures: Vec<String>,
    #[serde(default)]
    pub verification: Vec<String>,
    #[serde(default)]
    pub tests: Vec<String>,
    instructions: String,
}

fn portable(path: &str, folder: &str, extensions: &[&str]) -> bool {
    let Some((dir, file)) = path.split_once('/') else {
        return false;
    };
    let Some((stem, ext)) = file.split_once('.') else {
        return false;
    };
    dir == folder
        && extensions.contains(&ext)
        && (1..=64).contains(&stem.len())
        && stem
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        && !matches!(stem, "con" | "aux" | "prn" | "nul")
        && !(stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
}

impl Manifest {
    fn parse(source: &str) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_value(config::parse(source)?).map_err(|e| format!("bis.yaml: {e}"))?;
        if manifest.format != 1 || manifest.instructions != "README.md" {
            return Err("expected project format 1 with README.md instructions".into());
        }
        Ok(manifest)
    }

    fn paths(&self) -> Result<BTreeSet<&str>, String> {
        let mut paths = BTreeSet::from([MANIFEST, LOCK, "README.md"]);
        let docs = &["yaml", "json"][..];
        for (folder, ext, names) in [
            ("scenarios", docs, std::slice::from_ref(&self.scenario)),
            ("contracts", docs, self.openapi.as_slice()),
            ("scripts", &["bis"], self.scripts.as_slice()),
            ("fixtures", &["json"], self.fixtures.as_slice()),
            ("verification", &["json"], self.verification.as_slice()),
            ("tests", docs, self.tests.as_slice()),
        ] {
            for name in names {
                if !portable(name, folder, ext)
                    || !paths.insert(name.as_str())
                    || paths.len() > MAX_FILES
                {
                    return Err(format!("invalid, duplicate or excessive {folder} resource"));
                }
            }
        }
        Ok(paths)
    }
}

fn lock(files: &Files) -> String {
    let hashes: BTreeMap<_, _> = files
        .iter()
        .filter(|(k, _)| k.as_str() != LOCK)
        .map(|(k, s)| (k, fingerprint(s.as_bytes())))
        .collect();
    serde_json::json!({"format":1,"files":hashes}).to_string() + "\n"
}

pub(super) fn check(files: &mut Files, refresh: bool) -> Result<Manifest, String> {
    let manifest = Manifest::parse(files.get(MANIFEST).ok_or("missing bis.yaml")?)?;
    let paths = manifest.paths()?;
    if refresh {
        files.insert(LOCK.into(), lock(files));
    }
    if !paths.into_iter().eq(files.keys().map(String::as_str)) {
        return Err("project has missing or undeclared files".into());
    }
    if files.values().map(String::len).sum::<usize>() > LIMIT
        || files.values().any(|s| {
            s.trim().is_empty() || s.contains(['\r', '\0']) || s.contains("PRIVATE KEY-----")
        })
    {
        return Err(
            "expected nonempty UTF-8 project files without private keys, at most 256 KiB total"
                .into(),
        );
    }
    if files[LOCK] != lock(files) {
        return Err("bis.lock mismatch: review changes before running bis lock".into());
    }
    Ok(manifest)
}

fn read(reader: impl Read, budget: &mut usize) -> Result<String, String> {
    let mut s = String::new();
    reader
        .take((*budget + 1) as u64)
        .read_to_string(&mut s)
        .map_err(|_| "invalid UTF-8 or unreadable project file")?;
    *budget = budget
        .checked_sub(s.len())
        .ok_or("project exceeds 256 KiB")?;
    Ok(s)
}

#[cfg(windows)]
fn link(meta: &cap_std::fs::Metadata) -> bool {
    use cap_std::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn link(meta: &cap_std::fs::Metadata) -> bool {
    meta.is_symlink()
}

pub(super) fn directory(root: &Path, refresh: bool) -> Result<Files, String> {
    let dir =
        Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(|e| e.to_string())?;
    let mut budget = LIMIT;
    let mut load = |path: &str| -> Result<String, String> {
        if let Some((folder, _)) = path.split_once('/') {
            let parent = dir
                .symlink_metadata(folder)
                .map_err(|e| format!("{folder}: {e}"))?;
            if !parent.is_dir() || link(&parent) {
                return Err(format!("unsafe directory {folder}"));
            }
        }
        let meta = dir
            .symlink_metadata(path)
            .map_err(|e| format!("{path}: {e}"))?;
        if !meta.is_file() || link(&meta) {
            return Err(format!("expected regular file {path}"));
        }
        let file = dir.open(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(read(file, &mut budget)?.replace("\r\n", "\n"))
    };
    let source = load(MANIFEST)?;
    let manifest = Manifest::parse(&source)?;
    let mut files = Files::from([(MANIFEST.to_owned(), source)]);
    for path in manifest.paths()? {
        if path != MANIFEST && !(refresh && path == LOCK) {
            files.insert(path.into(), load(path)?);
        }
    }
    Ok(files)
}

pub(super) fn write(path: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    if replace {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn archive(files: &Files) -> Result<Vec<u8>, String> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .system(zip::System::Unix)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644)
        .compression_method(CompressionMethod::Stored);
    for (name, text) in files {
        writer
            .start_file(name.as_str(), options)
            .map_err(|e| e.to_string())?;
        writer
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    Ok(writer.finish().map_err(|e| e.to_string())?.into_inner())
}

pub(super) fn unpack(bytes: &[u8]) -> Result<Files, String> {
    if bytes.len() > MAX_BYTES {
        return Err("archive exceeds 1 MiB".into());
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "invalid project ZIP")?;
    if zip.len() > MAX_FILES {
        return Err("too many archive members".into());
    }
    let mut budget = LIMIT;
    let mut files = Files::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| "invalid ZIP entry")?;
        if !entry.is_file()
            || entry.compression() != CompressionMethod::Stored
            || entry.size() > budget as u64
            || entry.name_raw().len() > 96
        {
            return Err("invalid or oversized project member".into());
        }
        let path = std::str::from_utf8(entry.name_raw())
            .map_err(|_| "invalid path")?
            .to_owned();
        if files.insert(path, read(&mut entry, &mut budget)?).is_some() {
            return Err("duplicate ZIP member".into());
        }
    }
    // Covers hidden entries, alternate local names, offsets, metadata and trailing data.
    if archive(&files)? != bytes {
        return Err("expected canonical bis package archive".into());
    }
    Ok(files)
}
