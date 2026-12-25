//! Offline workspace copies. Source is read-only. Publish only after full recovery.
use business_integration_simulator::{Workspace, WorkspaceOptions};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use std::{fs, path::Path, time::Duration};

fn snapshot(
    source: &Path,
    target: &Path,
    limit_mib: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut input = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    input.busy_timeout(Duration::ZERO)?;
    input.execute_batch("PRAGMA trusted_schema=OFF")?;
    let read = input.transaction()?;
    let version: u32 = read.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version != 1 {
        return Err("unsupported workspace schema version".into());
    }
    let bytes: i64 = read.query_row(
        "SELECT page_size * page_count FROM pragma_page_size(), pragma_page_count()",
        [],
        |row| row.get(0),
    )?;
    if bytes > i64::from(limit_mib) * 1024 * 1024 {
        return Err("workspace exceeds size limit".into());
    }
    let mut output = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    {
        let backup = Backup::new(&read, &mut output)?;
        if !matches!(backup.step(-1)?, StepResult::Done) {
            return Err("workspace busy".into());
        }
    }
    output.execute_batch("PRAGMA trusted_schema=OFF")?;
    let check: String = output.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    if check != "ok" {
        return Err("workspace failed integrity check".into());
    }
    Ok(())
}

pub(super) fn copy_workspace(
    mut options: WorkspaceOptions,
    target: &Path,
    text: &str,
    external: Option<&str>,
    strict: bool,
    transforms: business_integration_simulator::TransformPolicy,
) -> Result<(), String> {
    let source = options.database.take().ok_or("missing --database source")?;
    if !source.is_file() {
        return Err("workspace source must be an existing file".into());
    }
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut path = target.as_os_str().to_owned();
        path.push(suffix);
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("choose a new destination without SQLite sidecars".into()),
        }
    }
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::Builder::new()
        .prefix(".bis-copy-")
        .suffix(".sqlite")
        .tempfile_in(dir)
        .map_err(|e| format!("cannot stage workspace: {e}"))?
        .into_temp_path();
    snapshot(&source, &stage, options.database_limit_mib)
        .map_err(|e| format!("cannot copy workspace: {e}"))?;
    options.database = Some(stage.to_path_buf());
    // Reuse every startup check, including access mode and pinned revisions.
    // No router is started and no timers run.
    drop(Workspace::open_with_transforms(
        text, external, strict, options, transforms,
    )?);
    stage
        .persist_noclobber(target)
        .map_err(|e| format!("cannot publish workspace copy: {e}"))?;
    Ok(())
}
