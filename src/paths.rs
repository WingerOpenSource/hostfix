use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::constants::APP_NAME;

/// All persistent files owned by HostFix.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub backup_dir: PathBuf,
    pub config_file: PathBuf,
    pub state_file: PathBuf,
}

impl AppPaths {
    /// Resolves `<Documents>/hostfix`. The folder is resolved through the
    /// Windows Known Folder API (via `dirs`), so redirected OneDrive Documents
    /// folders are handled correctly.
    pub fn discover() -> Result<Self, String> {
        let data_dir = match env::var_os("HOSTFIX_DATA_DIR").filter(|v| !v.is_empty()) {
            Some(custom) => PathBuf::from(custom),
            None => default_documents_dir()
                .ok_or_else(|| {
                    "Could not resolve the Documents folder. Set HOSTFIX_DATA_DIR to choose a data folder."
                        .to_string()
                })?
                .join(APP_NAME.to_ascii_lowercase()),
        };

        let data_dir = absolutize(&data_dir);
        Ok(Self {
            logs_dir: data_dir.join("logs"),
            backup_dir: data_dir.join("backup"),
            config_file: data_dir.join("config.json"),
            state_file: data_dir.join("state.json"),
            data_dir,
        })
    }

    pub fn ensure_base_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir)
            .map_err(|e| format!("Cannot create data folder '{}': {e}", self.data_dir.display()))?;
        fs::create_dir_all(&self.logs_dir)
            .map_err(|e| format!("Cannot create log folder '{}': {e}", self.logs_dir.display()))?;
        Ok(())
    }
}

fn default_documents_dir() -> Option<PathBuf> {
    if let Some(dir) = dirs::document_dir() {
        return Some(dir);
    }
    env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|home| home.join("Documents"))
}

/// Canonicalizes an existing path and removes the Windows `\\?\` verbatim
/// prefix. For paths that do not exist yet, resolves them against the current
/// directory lexically.
pub fn absolutize(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };

    match fs::canonicalize(&joined) {
        Ok(canonical) => strip_verbatim_prefix(canonical),
        Err(_) => joined,
    }
}

pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

/// Trims whitespace and matching quotes around a pasted path.
pub fn clean_path_input(input: &str) -> String {
    let mut value = input.trim();
    loop {
        let bytes = value.as_bytes();
        if bytes.len() >= 2
            && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
                || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
        {
            value = value[1..value.len() - 1].trim();
        } else {
            break;
        }
    }
    value.to_string()
}

/// Expands `%VAR%` references. Unknown variables are reported instead of
/// silently producing a broken folder name.
pub fn expand_env_vars(input: &str) -> Result<String, String> {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            result.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = &after[..end];
        if name.is_empty() {
            result.push('%');
        } else {
            match env::var(name) {
                Ok(value) => result.push_str(&value),
                Err(_) => {
                    return Err(format!(
                        "Environment variable '%{name}%' is not defined. Enter the full folder path instead."
                    ));
                }
            }
        }
        rest = &after[end + 1..];
    }
    result.push_str(rest);
    Ok(result)
}

/// Converts user input into an absolute, canonical folder path.
pub fn resolve_folder_input(input: &str) -> Result<PathBuf, String> {
    let cleaned = clean_path_input(input);
    if cleaned.is_empty() {
        return Err("The folder path is empty.".to_string());
    }
    let expanded = expand_env_vars(&cleaned)?;
    let expanded = expanded.trim();
    if expanded.is_empty() {
        return Err("The folder path is empty after expanding environment variables.".to_string());
    }

    let path = PathBuf::from(expanded);
    let absolute = absolutize(&path);
    if !absolute.exists() {
        return Err(format!("Folder does not exist: {}", absolute.display()));
    }
    if !absolute.is_dir() {
        return Err(format!("Path is not a folder: {}", absolute.display()));
    }
    Ok(absolute)
}

/// Checks that the folder looks like a Flowseal zapret root before HostFix
/// moves any files around.
pub fn validate_zapret_dir(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Folder does not exist: {}", path.display()));
    }
    if !path.is_dir() {
        return Err(format!("Path is not a folder: {}", path.display()));
    }

    let lists = path.join("lists");
    if lists.exists() && !lists.is_dir() {
        return Err(format!(
            "'{}' exists but is not a folder. This does not look like a zapret installation.",
            lists.display()
        ));
    }

    let markers = [
        lists.is_dir(),
        path.join("service.bat").is_file(),
        path.join("bin").is_dir(),
        path.join("winws2.exe").is_file(),
        path.join("winws.exe").is_file(),
        path.join("general.bat").is_file(),
    ];
    if !markers.iter().any(|found| *found) {
        return Err(format!(
            "'{}' does not look like a zapret folder (Flowseal/zapret-discord-youtube): lists, bin, winws2.exe or service.bat were not found.",
            path.display()
        ));
    }
    Ok(())
}

/// Case-insensitive on Windows, exact elsewhere.
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    let left = a
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    let right = b
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    if cfg!(windows) {
        left.eq_ignore_ascii_case(&right)
    } else {
        left == right
    }
}

/// Atomically writes a file (write to a sibling temp file, then rename).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp_name = path.as_os_str().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_name);

    let result = (|| {
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_matching_quotes() {
        assert_eq!(clean_path_input("  \"C:\\zapret\"  "), "C:\\zapret");
        assert_eq!(clean_path_input("'C:\\my folder'"), "C:\\my folder");
        assert_eq!(clean_path_input("C:\\zapret"), "C:\\zapret");
    }

    #[test]
    fn expands_known_environment_variable() {
        env::set_var("HOSTFIX_TEST_PATH_VAR", "C:\\from-env");
        assert_eq!(
            expand_env_vars("%HOSTFIX_TEST_PATH_VAR%\\zapret").unwrap(),
            "C:\\from-env\\zapret"
        );
        env::remove_var("HOSTFIX_TEST_PATH_VAR");
    }

    #[test]
    fn reports_unknown_environment_variable() {
        let err = expand_env_vars("%HOSTFIX_DEFINITELY_MISSING_VAR_42%\\zapret").unwrap_err();
        assert!(err.contains("HOSTFIX_DEFINITELY_MISSING_VAR_42"));
    }

    #[test]
    fn validates_zapret_markers() {
        let dir = tempfile::tempdir().unwrap();
        assert!(validate_zapret_dir(dir.path()).is_err());
        fs::create_dir(dir.path().join("lists")).unwrap();
        assert!(validate_zapret_dir(dir.path()).is_ok());
    }

    #[test]
    fn verbatim_prefix_is_removed() {
        assert_eq!(
            strip_verbatim_prefix(PathBuf::from(r"\\?\C:\zapret")),
            PathBuf::from(r"C:\zapret")
        );
        assert_eq!(
            strip_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\server\share")
        );
    }
}
