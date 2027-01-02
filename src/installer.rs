use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Local;

use crate::config::InstallState;
use crate::constants::FALLBACK_LIST_FILES;
use crate::logger::Logger;
use crate::paths::{paths_equal, validate_zapret_dir, AppPaths};
use crate::remote::{validate_remote_name, RemoteFile, Repository};

#[derive(Debug, Clone)]
pub struct InstallReport {
    pub target_dir: PathBuf,
    pub lists_dir: PathBuf,
    pub backup_dir: PathBuf,
    /// Names of the files written to the lists folder.
    pub files: Vec<String>,
    pub total_bytes: usize,
    pub backed_up_now: usize,
    pub backup_total: usize,
    pub updated_existing: bool,
    pub used_fallback_manifest: bool,
}

#[derive(Debug, Clone)]
pub struct RollbackReport {
    pub target_dir: PathBuf,
    pub backup_dir: PathBuf,
    pub removed_files: Vec<String>,
    pub restored_files: Vec<String>,
    pub cleaned_backup_entries: usize,
}

/// Downloads every file from `config/zapret/lists`, moves the current lists
/// contents into `<Documents>/hostfix/backup` and writes the new files.
///
/// Everything is downloaded into memory first, so network errors never leave
/// the zapret folder half-modified. File operations roll back on failure.
pub fn install(
    repo: &Repository,
    paths: &AppPaths,
    target_dir: &Path,
    logger: &mut Logger,
) -> Result<InstallReport, String> {
    validate_zapret_dir(target_dir)?;

    logger.step(format!(
        "Installing zapret lists into {}",
        target_dir.display()
    ));
    if !target_dir.to_string_lossy().is_ascii() {
        logger.warn(
            "The zapret folder path contains non-ASCII characters. Flowseal's zapret may not work correctly with such a path.",
        );
    }
    logger.info(format!(
        "Source: {} (branch '{}', folder '{}')",
        repo.lists_url(),
        repo.branch,
        crate::constants::REPO_LISTS_PATH
    ));

    let (remote_files, used_fallback_manifest) = fetch_listing(repo, logger);
    check_unique_names(&remote_files)?;

    let downloads = download_all(repo, &remote_files, logger)?;
    let total_bytes: usize = downloads.iter().map(|(_, bytes)| bytes.len()).sum();

    let existing_state = InstallState::load(&paths.state_file)?;
    if let Some(state) = existing_state {
        validate_state_paths(&state)?;
        if paths_equal(&state.target_dir, target_dir) {
            logger.info(format!(
                "Existing HostFix installation detected in '{}'. Updating lists and keeping the original backup.",
                state.target_dir.display()
            ));
            let report = update_existing(paths, state, &downloads, logger)?;
            logger.ok(format!(
                "Updated {} file(s) ({} bytes) in {}",
                report.files.len(),
                total_bytes,
                report.lists_dir.display()
            ));
            return Ok(InstallReport {
                used_fallback_manifest,
                total_bytes,
                ..report
            });
        }

        logger.warn(format!(
            "HostFix is already installed in another folder: {}",
            state.target_dir.display()
        ));
        logger.info("Rolling back the previous folder before installing into the new one.");
        let previous = rollback_state(state, paths, logger)?;
        logger.ok(format!(
            "Previous installation rolled back ({} file(s) restored, {} file(s) removed).",
            previous.restored_files.len(),
            previous.removed_files.len()
        ));
    }

    let report = fresh_install(paths, target_dir, &downloads, logger)?;
    logger.ok(format!(
        "Installed {} file(s) ({} bytes) into {}",
        report.files.len(),
        total_bytes,
        report.lists_dir.display()
    ));
    Ok(InstallReport {
        used_fallback_manifest,
        total_bytes,
        ..report
    })
}

fn fetch_listing(repo: &Repository, logger: &mut Logger) -> (Vec<RemoteFile>, bool) {
    logger.action(format!("LIST      GET {}", repo.contents_api_url()));
    match repo.list_files() {
        Ok(files) => {
            logger.ok(format!(
                "Repository listing received: {} file(s).",
                files.len()
            ));
            (files, false)
        }
        Err(err) => {
            logger.warn(format!(
                "Could not list repository files through the GitHub API: {err}"
            ));
            logger.warn(
                "Falling back to the built-in file manifest. Files are still downloaded from the repository.",
            );
            let files = FALLBACK_LIST_FILES
                .iter()
                .map(|name| RemoteFile {
                    name: (*name).to_string(),
                    repo_path: format!("{}/{}", crate::constants::REPO_LISTS_PATH, name),
                    size: None,
                })
                .collect();
            (files, true)
        }
    }
}

fn check_unique_names(files: &[RemoteFile]) -> Result<(), String> {
    let mut seen = HashSet::new();
    for file in files {
        validate_remote_name(&file.name)?;
        let key = file.name.to_ascii_lowercase();
        if !seen.insert(key) {
            return Err(format!(
                "Repository contains file names that differ only by letter case ('{}'); this is not safe on Windows.",
                file.name
            ));
        }
    }
    Ok(())
}

fn download_all(
    repo: &Repository,
    files: &[RemoteFile],
    logger: &mut Logger,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    logger.step(format!("Downloading {} file(s) from the repository", files.len()));
    let mut downloads = Vec::with_capacity(files.len());

    for file in files {
        let url = repo.raw_url(&file.repo_path);
        logger.action(format!("DOWNLOAD  {} <- {}", file.name, url));
        match repo.download(file) {
            Ok(bytes) => {
                logger.action(format!(
                    "          {} downloaded ({} bytes)",
                    file.name,
                    bytes.len()
                ));
                downloads.push((file.name.clone(), bytes));
            }
            Err(err) => {
                logger.error(format!("Failed to download '{}': {err}", file.name));
                logger.info("No local files were changed because the download did not complete.");
                return Err(format!(
                    "Could not download '{}'. Nothing on disk was changed.",
                    file.name
                ));
            }
        }
    }
    Ok(downloads)
}

fn fresh_install(
    paths: &AppPaths,
    target_dir: &Path,
    downloads: &[(String, Vec<u8>)],
    logger: &mut Logger,
) -> Result<InstallReport, String> {
    let lists_dir = target_dir.join("lists");
    let mut created_lists_dir = false;

    if lists_dir.exists() {
        if !lists_dir.is_dir() {
            let err = format!("'{}' exists but is not a folder.", lists_dir.display());
            logger.error(&err);
            return Err(err);
        }
    } else {
        fs::create_dir_all(&lists_dir).map_err(|e| {
            let err = format!("Cannot create lists folder '{}': {e}", lists_dir.display());
            logger.error(&err);
            err
        })?;
        created_lists_dir = true;
        logger.action(format!("CREATE    {}", lists_dir.display()));
    }

    prepare_backup_dir(paths, logger)?;

    let existing_files = collect_files(&lists_dir)?;
    logger.step(format!(
        "Backing up existing files from {} to {}",
        lists_dir.display(),
        paths.backup_dir.display()
    ));
    if existing_files.is_empty() {
        logger.info("The lists folder is empty; there is nothing to back up.");
    }

    let mut moved: Vec<PathBuf> = Vec::new();
    for relative in &existing_files {
        let source = lists_dir.join(relative);
        let destination = paths.backup_dir.join(relative);
        if let Err(e) = move_file_replace(&source, &destination) {
            logger.error(format!(
                "Failed to move '{}' to backup: {e}",
                source.display()
            ));
            undo_fresh_install(&lists_dir, &paths.backup_dir, &[], &moved, logger);
            cleanup_created_lists_dir(&lists_dir, created_lists_dir);
            return Err(format!(
                "Could not back up '{}'. Installation was aborted and no lists were replaced.",
                relative.display()
            ));
        }
        logger.action(format!(
            "BACKUP    {} -> {}",
            source.display(),
            destination.display()
        ));
        moved.push(relative.clone());
    }

    logger.step(format!(
        "Writing {} downloaded file(s) to {}",
        downloads.len(),
        lists_dir.display()
    ));
    let mut written: Vec<PathBuf> = Vec::new();
    for (name, bytes) in downloads {
        let destination = lists_dir.join(name);
        if destination.exists() && !destination.is_file() {
            let err = format!(
                "Cannot write '{}': a folder with that name exists.",
                destination.display()
            );
            logger.error(&err);
            undo_fresh_install(&lists_dir, &paths.backup_dir, &written, &moved, logger);
            cleanup_created_lists_dir(&lists_dir, created_lists_dir);
            return Err(err);
        }
        if let Err(e) = fs::write(&destination, bytes) {
            logger.error(format!("Failed to write '{}': {e}", destination.display()));
            undo_fresh_install(&lists_dir, &paths.backup_dir, &written, &moved, logger);
            cleanup_created_lists_dir(&lists_dir, created_lists_dir);
            return Err(format!(
                "Could not write '{}'. Previous files were put back from backup.",
                destination.display()
            ));
        }
        logger.action(format!(
            "WRITE     {} -> {} ({} bytes)",
            name,
            destination.display(),
            bytes.len()
        ));
        written.push(PathBuf::from(name));
    }

    let state = InstallState {
        schema: 1,
        target_dir: target_dir.to_path_buf(),
        lists_dir: lists_dir.clone(),
        installed_at: timestamp(),
        installed_files: downloads.iter().map(|(name, _)| name.clone()).collect(),
        created_lists_dir,
    };

    if let Err(err) = state.save(&paths.state_file) {
        logger.error(&err);
        undo_fresh_install(&lists_dir, &paths.backup_dir, &written, &moved, logger);
        cleanup_created_lists_dir(&lists_dir, created_lists_dir);
        return Err("Could not save installation state. Previous files were put back from backup.".to_string());
    }
    logger.action(format!(
        "STATE     Saved {}",
        paths.state_file.display()
    ));

    let backup_total = collect_files(&paths.backup_dir).map(|f| f.len()).unwrap_or(0);

    Ok(InstallReport {
        target_dir: target_dir.to_path_buf(),
        lists_dir,
        backup_dir: paths.backup_dir.clone(),
        files: downloads.iter().map(|(name, _)| name.clone()).collect(),
        total_bytes: downloads.iter().map(|(_, bytes)| bytes.len()).sum(),
        backed_up_now: moved.len(),
        backup_total,
        updated_existing: false,
        used_fallback_manifest: false,
    })
}

fn update_existing(
    paths: &AppPaths,
    mut state: InstallState,
    downloads: &[(String, Vec<u8>)],
    logger: &mut Logger,
) -> Result<InstallReport, String> {
    let lists_dir = state.lists_dir.clone();
    if lists_dir.exists() {
        if !lists_dir.is_dir() {
            let err = format!("'{}' exists but is not a folder.", lists_dir.display());
            logger.error(&err);
            return Err(err);
        }
    } else {
        fs::create_dir_all(&lists_dir).map_err(|e| {
            let err = format!("Cannot recreate lists folder '{}': {e}", lists_dir.display());
            logger.error(&err);
            err
        })?;
        state.created_lists_dir = true;
        logger.warn(format!(
            "The lists folder was missing and was recreated: {}",
            lists_dir.display()
        ));
    }

    let mut previous_names = Vec::new();
    for name in &state.installed_files {
        validate_state_file_name(name)?;
        if !previous_names.contains(name) {
            previous_names.push(name.clone());
        }
    }

    let new_names: Vec<String> = downloads.iter().map(|(name, _)| name.clone()).collect();
    let new_set: HashSet<&str> = new_names.iter().map(String::as_str).collect();

    let mut affected: BTreeSet<String> = previous_names.iter().cloned().collect();
    affected.extend(new_names.iter().cloned());

    // Snapshot every file that may change, so a failed disk write can be undone.
    let mut snapshots: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
    for name in &affected {
        let file = lists_dir.join(name);
        let snapshot = if file.exists() {
            if !file.is_file() {
                let err = format!("'{}' is not a regular file.", file.display());
                logger.error(&err);
                return Err(err);
            }
            Some(fs::read(&file).map_err(|e| {
                let err = format!("Cannot read '{}' before updating: {e}", file.display());
                logger.error(&err);
                err
            })?)
        } else {
            None
        };
        snapshots.insert(name.clone(), snapshot);
    }

    for old_name in &previous_names {
        if new_set.contains(old_name.as_str()) {
            continue;
        }
        let file = lists_dir.join(old_name);
        if file.is_file() {
            if let Err(e) = fs::remove_file(&file) {
                logger.error(format!("Failed to remove old '{}': {e}", file.display()));
                restore_snapshots(&lists_dir, &snapshots, logger);
                return Err(format!(
                    "Could not remove obsolete file '{}'; the update was undone.",
                    file.display()
                ));
            }
            logger.action(format!(
                "DELETE    {} (no longer present in the repository)",
                file.display()
            ));
        }
    }

    for (name, bytes) in downloads {
        let destination = lists_dir.join(name);
        if let Err(e) = fs::write(&destination, bytes) {
            logger.error(format!("Failed to write '{}': {e}", destination.display()));
            restore_snapshots(&lists_dir, &snapshots, logger);
            return Err(format!(
                "Could not write '{}'. The update was undone.",
                destination.display()
            ));
        }
        logger.action(format!(
            "WRITE     {} -> {} ({} bytes)",
            name,
            destination.display(),
            bytes.len()
        ));
    }

    state.installed_files = new_names;
    state.installed_at = timestamp();
    if let Err(err) = state.save(&paths.state_file) {
        logger.error(&err);
        restore_snapshots(&lists_dir, &snapshots, logger);
        return Err("Could not save installation state. The update was undone.".to_string());
    }
    logger.action(format!("STATE     Updated {}", paths.state_file.display()));

    let backup_total = collect_files(&paths.backup_dir).map(|f| f.len()).unwrap_or(0);

    Ok(InstallReport {
        target_dir: state.target_dir.clone(),
        lists_dir,
        backup_dir: paths.backup_dir.clone(),
        files: downloads.iter().map(|(name, _)| name.clone()).collect(),
        total_bytes: downloads.iter().map(|(_, bytes)| bytes.len()).sum(),
        backed_up_now: 0,
        backup_total,
        updated_existing: true,
        used_fallback_manifest: false,
    })
}

fn restore_snapshots(
    lists_dir: &Path,
    snapshots: &BTreeMap<String, Option<Vec<u8>>>,
    logger: &mut Logger,
) {
    for (name, snapshot) in snapshots {
        let file = lists_dir.join(name);
        match snapshot {
            Some(bytes) => {
                if fs::write(&file, bytes).is_ok() {
                    logger.action(format!("UNDO      Restored previous {}", file.display()));
                } else {
                    logger.error(format!("UNDO FAILED for {}", file.display()));
                }
            }
            None => {
                if file.is_file() && fs::remove_file(&file).is_ok() {
                    logger.action(format!("UNDO      Removed new {}", file.display()));
                }
            }
        }
    }
}

fn undo_fresh_install(
    lists_dir: &Path,
    backup_dir: &Path,
    written: &[PathBuf],
    moved: &[PathBuf],
    logger: &mut Logger,
) {
    for name in written.iter().rev() {
        let file = lists_dir.join(name);
        if file.is_file() && fs::remove_file(&file).is_ok() {
            logger.action(format!("UNDO      Removed new {}", file.display()));
        }
    }
    for relative in moved.iter().rev() {
        let source = backup_dir.join(relative);
        let destination = lists_dir.join(relative);
        if move_file_replace(&source, &destination).is_ok() {
            logger.action(format!(
                "UNDO      Restored {} -> {}",
                source.display(),
                destination.display()
            ));
        } else {
            logger.error(format!(
                "UNDO FAILED: could not restore '{}' from '{}'",
                destination.display(),
                source.display()
            ));
        }
    }
}

fn cleanup_created_lists_dir(lists_dir: &Path, created: bool) {
    if !created {
        return;
    }
    // remove_dir only succeeds when the folder is empty.
    let _ = fs::remove_dir(lists_dir);
}

fn prepare_backup_dir(paths: &AppPaths, logger: &mut Logger) -> Result<(), String> {
    if paths.backup_dir.exists() && !paths.backup_dir.is_dir() {
        let err = format!(
            "Backup path '{}' exists but is not a folder.",
            paths.backup_dir.display()
        );
        logger.error(&err);
        return Err(err);
    }

    let has_leftovers = paths
        .backup_dir
        .is_dir()
        .then(|| fs::read_dir(&paths.backup_dir).ok())
        .flatten()
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false);

    if has_leftovers {
        // No installation state points at this backup, so it belongs to an
        // interrupted or manually modified run. Preserve it instead of
        // overwriting the files with a new backup.
        let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
        let mut archive = paths.data_dir.join(format!("backup-leftover-{stamp}"));
        let mut counter = 1;
        while archive.exists() {
            archive = paths
                .data_dir
                .join(format!("backup-leftover-{stamp}-{counter}"));
            counter += 1;
        }
        fs::rename(&paths.backup_dir, &archive).map_err(|e| {
            let err = format!(
                "Found leftover backup data but could not preserve it as '{}': {e}",
                archive.display()
            );
            logger.error(&err);
            err
        })?;
        logger.warn(format!(
            "Found backup data without an active installation. It was preserved at {}",
            archive.display()
        ));
    }

    fs::create_dir_all(&paths.backup_dir).map_err(|e| {
        let err = format!(
            "Cannot create backup folder '{}': {e}",
            paths.backup_dir.display()
        );
        logger.error(&err);
        err
    })?;
    Ok(())
}

/// Restores files from `<Documents>/hostfix/backup` and removes files written
/// by HostFix. Returns `Ok(None)` when there is no active installation.
pub fn rollback(paths: &AppPaths, logger: &mut Logger) -> Result<Option<RollbackReport>, String> {
    let Some(state) = InstallState::load(&paths.state_file)? else {
        logger.info("No active HostFix installation was found (state.json is missing). Nothing to remove.");
        let leftovers = paths
            .backup_dir
            .is_dir()
            .then(|| collect_files(&paths.backup_dir).ok())
            .flatten()
            .unwrap_or_default();
        if !leftovers.is_empty() {
            logger.warn(format!(
                "The backup folder '{}' is not empty and was left untouched.",
                paths.backup_dir.display()
            ));
        }
        return Ok(None);
    };

    let report = rollback_state(state, paths, logger)?;
    logger.ok(format!(
        "Rolled back {}: {} file(s) restored from backup, {} file(s) removed from lists.",
        report.target_dir.display(),
        report.restored_files.len(),
        report.removed_files.len()
    ));
    Ok(Some(report))
}

fn rollback_state(
    state: InstallState,
    paths: &AppPaths,
    logger: &mut Logger,
) -> Result<RollbackReport, String> {
    validate_state_paths(&state)?;
    let target_dir = state.target_dir.clone();
    let lists_dir = state.lists_dir.clone();

    logger.step(format!(
        "Rolling back HostFix installation in {}",
        target_dir.display()
    ));

    if !target_dir.is_dir() {
        let err = format!(
            "Zapret folder no longer exists: {}. Installation state and backup were kept.",
            target_dir.display()
        );
        logger.error(&err);
        return Err(err);
    }
    if lists_dir.exists() && !lists_dir.is_dir() {
        let err = format!("'{}' exists but is not a folder.", lists_dir.display());
        logger.error(&err);
        return Err(err);
    }
    if !lists_dir.exists() {
        fs::create_dir_all(&lists_dir).map_err(|e| {
            let err = format!("Cannot recreate lists folder '{}': {e}", lists_dir.display());
            logger.error(&err);
            err
        })?;
        logger.action(format!("CREATE    {}", lists_dir.display()));
    }

    for name in &state.installed_files {
        validate_state_file_name(name)?;
    }

    let backup_files = if paths.backup_dir.is_dir() {
        collect_files(&paths.backup_dir)?
    } else {
        Vec::new()
    };
    let backup_set: HashSet<PathBuf> = backup_files.iter().cloned().collect();

    logger.info(format!(
        "Restoring {} backed-up file(s) from {}",
        backup_files.len(),
        paths.backup_dir.display()
    ));

    let mut restored_files = Vec::new();
    for relative in &backup_files {
        let source = paths.backup_dir.join(relative);
        let destination = lists_dir.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                let err = format!("Cannot create folder '{}': {e}", parent.display());
                logger.error(&err);
                err
            })?;
        }
        if let Err(e) = fs::copy(&source, &destination) {
            logger.error(format!(
                "Failed to restore '{}' -> '{}': {e}",
                source.display(),
                destination.display()
            ));
            return Err(format!(
                "Could not restore '{}' from backup. Backup and state were kept; you can retry.",
                relative.display()
            ));
        }
        logger.action(format!(
            "RESTORE   {} -> {}",
            source.display(),
            destination.display()
        ));
        restored_files.push(relative.to_string_lossy().replace('\\', "/"));
    }

    let mut removed_files = Vec::new();
    for name in &state.installed_files {
        let relative = PathBuf::from(name);
        if backup_set.contains(&relative) {
            // The original file was already copied over the installed copy.
            continue;
        }
        let file = lists_dir.join(&relative);
        if !file.exists() {
            continue;
        }
        if !file.is_file() {
            logger.warn(format!(
                "Skipping '{}': expected a file but found a folder.",
                file.display()
            ));
            continue;
        }
        if let Err(e) = fs::remove_file(&file) {
            logger.error(format!("Failed to delete '{}': {e}", file.display()));
            return Err(format!(
                "Could not delete '{}'. Backup and state were kept; you can retry.",
                file.display()
            ));
        }
        logger.action(format!("DELETE    {}", file.display()));
        removed_files.push(name.clone());
    }

    match fs::remove_file(&paths.state_file) {
        Ok(()) => logger.action(format!("STATE     Removed {}", paths.state_file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            let err = format!(
                "Could not remove installation state '{}': {e}",
                paths.state_file.display()
            );
            logger.error(&err);
            return Err(err);
        }
    }

    let mut cleaned_backup_entries = 0;
    if paths.backup_dir.is_dir() {
        match clear_directory_contents(&paths.backup_dir, logger) {
            Ok(count) => {
                cleaned_backup_entries = count;
                logger.action(format!(
                    "CLEAN     Emptied backup folder {} ({} entr{})",
                    paths.backup_dir.display(),
                    count,
                    if count == 1 { "y" } else { "ies" }
                ));
            }
            Err(e) => {
                logger.warn(format!(
                    "Files were restored, but the backup folder could not be fully cleaned: {e}"
                ));
            }
        }
    }

    if state.created_lists_dir && lists_dir.is_dir() {
        let is_empty = fs::read_dir(&lists_dir)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if is_empty {
            match fs::remove_dir(&lists_dir) {
                Ok(()) => logger.action(format!(
                    "REMOVE    {} (folder created by HostFix and now empty)",
                    lists_dir.display()
                )),
                Err(e) => logger.warn(format!(
                    "Could not remove empty lists folder '{}': {e}",
                    lists_dir.display()
                )),
            }
        }
    }

    if state.created_lists_dir && !lists_dir.exists() {
        // Original lists folder did not exist, so there is nothing left to restore.
    }

    Ok(RollbackReport {
        target_dir,
        backup_dir: paths.backup_dir.clone(),
        removed_files,
        restored_files,
        cleaned_backup_entries,
    })
}

fn clear_directory_contents(dir: &Path, logger: &mut Logger) -> Result<usize, String> {
    let mut removed = 0;
    let entries = fs::read_dir(dir).map_err(|e| format!("Cannot read '{}': {e}", dir.display()))?;
    let mut entries: Vec<_> = entries
        .filter_map(|entry| entry.ok())
        .collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Cannot inspect '{}': {e}", path.display()))?;
        if file_type.is_dir() {
            removed += clear_directory_contents(&path, logger)?;
            fs::remove_dir(&path)
                .map_err(|e| format!("Cannot remove backup folder '{}': {e}", path.display()))?;
            logger.action(format!("CLEAN     Removed backup folder {}", path.display()));
            removed += 1;
        } else {
            fs::remove_file(&path)
                .map_err(|e| format!("Cannot remove backup file '{}': {e}", path.display()))?;
            logger.action(format!("CLEAN     Removed backup file {}", path.display()));
            removed += 1;
        }
    }
    Ok(removed)
}

/// Collects regular files below `root` as sorted relative paths.
pub fn collect_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut result = Vec::new();
    if !root.exists() {
        return Ok(result);
    }
    collect_files_recursive(root, Path::new(""), &mut result)?;
    result.sort();
    Ok(result)
}

fn collect_files_recursive(
    root: &Path,
    prefix: &Path,
    output: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let dir = root.join(prefix);
    let entries = fs::read_dir(&dir)
        .map_err(|e| format!("Cannot read folder '{}': {e}", dir.display()))?;
    let mut entries: Vec<_> = entries.filter_map(|entry| entry.ok()).collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let relative = prefix.join(entry.file_name());
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Cannot inspect '{}': {e}", path.display()))?;
        if file_type.is_dir() {
            collect_files_recursive(root, &relative, output)?;
        } else {
            output.push(relative);
        }
    }
    Ok(())
}

/// Moves a file and replaces the destination. Falls back to copy + delete
/// when source and destination are on different volumes.
fn move_file_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    if destination.exists() {
        if destination.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination is a folder",
            ));
        }
        fs::remove_file(destination)?;
    }
    match fs::rename(source, destination) {
        Ok(()) => Ok(()),
        Err(rename_error) => {
            fs::copy(source, destination).map_err(|copy_error| {
                std::io::Error::new(
                    copy_error.kind(),
                    format!("rename failed ({rename_error}); copy failed ({copy_error})"),
                )
            })?;
            fs::remove_file(source)?;
            Ok(())
        }
    }
}

fn validate_state_paths(state: &InstallState) -> Result<(), String> {
    let expected_lists = state.target_dir.join("lists");
    if !paths_equal(&state.lists_dir, &expected_lists) {
        return Err(format!(
            "Installation state is inconsistent: lists folder '{}' is not inside target '{}'. Backup and state were kept.",
            state.lists_dir.display(),
            state.target_dir.display()
        ));
    }
    Ok(())
}

fn validate_state_file_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
    {
        return Err(format!(
            "Installation state contains an unsafe file name: '{name}'. Restore the backup manually or delete state.json."
        ));
    }
    let path = Path::new(name);
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(format!(
            "Installation state contains an unsafe file name: '{name}'. Restore the backup manually or delete state.json."
        )),
    }
}

fn timestamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    type Routes = Arc<Mutex<HashMap<String, (u16, String, Vec<u8>)>>>;

    fn spawn_server(routes: Routes) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let routes = Arc::clone(&routes);
                thread::spawn(move || {
                    let mut buffer = [0u8; 8192];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]);
                    let target = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    let route = routes.lock().unwrap().get(&target).cloned();
                    let (code, reason, body) = route.unwrap_or_else(|| {
                        (404, "Not Found".to_string(), b"not found".to_vec())
                    });
                    let header = format!(
                        "HTTP/1.1 {code} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(&body);
                });
            }
        });
        format!("http://{address}")
    }

    fn set_api(routes: &Routes, files: &[(&str, &str)]) {
        let entries: Vec<serde_json::Value> = files
            .iter()
            .map(|(name, _)| {
                serde_json::json!({
                    "name": name,
                    "path": format!("config/zapret/lists/{name}"),
                    "type": "file",
                    "size": 1
                })
            })
            .collect();
        routes.lock().unwrap().insert(
            "/repos/test/hostfix/contents/config/zapret/lists?ref=main".to_string(),
            (
                200,
                "OK".to_string(),
                serde_json::to_vec(&entries).unwrap(),
            ),
        );
        for (name, body) in files {
            routes.lock().unwrap().insert(
                format!("/test/hostfix/main/config/zapret/lists/{name}"),
                (200, "OK".to_string(), body.as_bytes().to_vec()),
            );
        }
    }

    fn test_paths(root: &Path) -> AppPaths {
        let data_dir = root.join("data");
        AppPaths {
            logs_dir: data_dir.join("logs"),
            backup_dir: data_dir.join("backup"),
            config_file: data_dir.join("config.json"),
            state_file: data_dir.join("state.json"),
            data_dir,
        }
    }

    fn test_repo(base: &str) -> Repository {
        Repository {
            owner: "test".to_string(),
            name: "hostfix".to_string(),
            branch: "main".to_string(),
            api_base: base.to_string(),
            raw_base: base.to_string(),
            token: None,
        }
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn install_update_and_rollback_roundtrip() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        paths.ensure_base_dirs().unwrap();
        let mut logger = Logger::new(&paths.logs_dir).unwrap();

        let zapret = temp.path().join("zapret");
        let lists = zapret.join("lists");
        fs::create_dir_all(&lists).unwrap();
        fs::write(lists.join("old.txt"), "old backup").unwrap();
        fs::write(lists.join("a.txt"), "original a").unwrap();
        fs::create_dir_all(zapret.join("bin")).unwrap();

        let routes: Routes = Arc::new(Mutex::new(HashMap::new()));
        let base = spawn_server(Arc::clone(&routes));
        let repo = test_repo(&base);

        set_api(
            &routes,
            &[("a.txt", "new a"), ("b.txt", "new b"), ("old.txt", "new old")],
        );

        let report = install(&repo, &paths, &zapret, &mut logger).unwrap();
        assert_eq!(report.files.len(), 3);
        assert_eq!(report.backed_up_now, 2);
        assert_eq!(report.backup_total, 2);
        assert!(!report.updated_existing);
        assert_eq!(read(&lists.join("a.txt")), "new a");
        assert_eq!(read(&lists.join("b.txt")), "new b");
        assert_eq!(read(&lists.join("old.txt")), "new old");
        assert_eq!(read(&paths.backup_dir.join("a.txt")), "original a");
        assert_eq!(read(&paths.backup_dir.join("old.txt")), "old backup");
        assert!(paths.state_file.exists());

        // Second install into the same folder updates files, removes files
        // that disappeared from the repository and keeps the original backup.
        set_api(&routes, &[("a.txt", "newer a"), ("c.txt", "new c")]);
        let report = install(&repo, &paths, &zapret, &mut logger).unwrap();
        assert!(report.updated_existing);
        assert_eq!(report.backed_up_now, 0);
        assert_eq!(read(&lists.join("a.txt")), "newer a");
        assert_eq!(read(&lists.join("c.txt")), "new c");
        assert!(!lists.join("b.txt").exists());
        assert!(!lists.join("old.txt").exists());
        assert_eq!(read(&paths.backup_dir.join("a.txt")), "original a");
        assert_eq!(read(&paths.backup_dir.join("old.txt")), "old backup");

        let rollback_report = rollback(&paths, &mut logger).unwrap().unwrap();
        assert_eq!(rollback_report.restored_files.len(), 2);
        assert_eq!(rollback_report.removed_files, vec!["c.txt".to_string()]);
        assert_eq!(read(&lists.join("a.txt")), "original a");
        assert_eq!(read(&lists.join("old.txt")), "old backup");
        assert!(!lists.join("c.txt").exists());
        assert!(!paths.state_file.exists());
        assert!(collect_files(&paths.backup_dir).unwrap().is_empty());

        // A second rollback is a harmless no-op.
        assert!(rollback(&paths, &mut logger).unwrap().is_none());
    }

    #[test]
    fn network_failure_leaves_lists_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        paths.ensure_base_dirs().unwrap();
        let mut logger = Logger::new(&paths.logs_dir).unwrap();

        let zapret = temp.path().join("zapret");
        let lists = zapret.join("lists");
        fs::create_dir_all(&lists).unwrap();
        fs::write(lists.join("keep.txt"), "keep me").unwrap();

        let routes: Routes = Arc::new(Mutex::new(HashMap::new()));
        let base = spawn_server(Arc::clone(&routes));
        let repo = test_repo(&base);

        // API lists two files, but only the first one can be downloaded.
        let entries = serde_json::json!([
            {"name": "a.txt", "path": "config/zapret/lists/a.txt", "type": "file", "size": 1},
            {"name": "missing.txt", "path": "config/zapret/lists/missing.txt", "type": "file", "size": 1}
        ]);
        routes.lock().unwrap().insert(
            "/repos/test/hostfix/contents/config/zapret/lists?ref=main".to_string(),
            (200, "OK".to_string(), serde_json::to_vec(&entries).unwrap()),
        );
        routes.lock().unwrap().insert(
            "/test/hostfix/main/config/zapret/lists/a.txt".to_string(),
            (200, "OK".to_string(), b"new a".to_vec()),
        );

        assert!(install(&repo, &paths, &zapret, &mut logger).is_err());
        assert_eq!(read(&lists.join("keep.txt")), "keep me");
        assert!(!lists.join("a.txt").exists());
        assert!(!paths.state_file.exists());
        assert!(!paths.backup_dir.exists());
    }

    #[test]
    fn install_into_another_folder_rolls_back_previous_one() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        paths.ensure_base_dirs().unwrap();
        let mut logger = Logger::new(&paths.logs_dir).unwrap();

        let first = temp.path().join("zapret-one");
        let second = temp.path().join("zapret-two");
        for root in [&first, &second] {
            fs::create_dir_all(root.join("lists")).unwrap();
            fs::create_dir_all(root.join("bin")).unwrap();
        }
        fs::write(first.join("lists").join("original.txt"), "first original").unwrap();
        fs::write(second.join("lists").join("other.txt"), "second original").unwrap();

        let routes: Routes = Arc::new(Mutex::new(HashMap::new()));
        let base = spawn_server(Arc::clone(&routes));
        let repo = test_repo(&base);
        set_api(&routes, &[("original.txt", "new original")]);

        install(&repo, &paths, &first, &mut logger).unwrap();
        install(&repo, &paths, &second, &mut logger).unwrap();

        assert_eq!(read(&first.join("lists").join("original.txt")), "first original");
        assert_eq!(read(&second.join("lists").join("original.txt")), "new original");
        assert_eq!(read(&second.join("lists").join("other.txt")), "second original");
        assert_eq!(read(&paths.backup_dir.join("other.txt")), "second original");
        assert!(!paths.backup_dir.join("original.txt").exists());

        rollback(&paths, &mut logger).unwrap().unwrap();
        assert_eq!(read(&second.join("lists").join("other.txt")), "second original");
        assert!(!second.join("lists").join("original.txt").exists());
    }
}
