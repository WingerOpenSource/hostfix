use std::env;
use std::io::Read;
use std::time::Duration;

use serde::Deserialize;

use crate::constants::{
    APP_VERSION, REPO_BRANCH, REPO_LISTS_PATH, REPO_NAME, REPO_OWNER, SOURCE_URL,
};

const MAX_API_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Repository {
    pub owner: String,
    pub name: String,
    pub branch: String,
    pub api_base: String,
    pub raw_base: String,
    pub(crate) token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: String,
    pub repo_path: String,
    pub size: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ContentEntry {
    name: String,
    path: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    size: Option<u64>,
}

impl Repository {
    /// Defaults point at WingerOpenSource/hostfix. Environment overrides exist
    /// for forks and local testing; see README (Environment variables).
    pub fn from_env() -> Self {
        let (mut owner, mut name) = (REPO_OWNER.to_string(), REPO_NAME.to_string());
        if let Ok(value) = env::var("HOSTFIX_REPO") {
            let value = value.trim();
            if let Some((left, right)) = value.split_once('/') {
                if !left.is_empty() && !right.is_empty() && !right.contains('/') {
                    owner = left.to_string();
                    name = right.to_string();
                }
            }
        }

        let branch = env::var("HOSTFIX_BRANCH")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| REPO_BRANCH.to_string());

        let api_base = env::var("HOSTFIX_API_BASE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "https://api.github.com".to_string());
        let raw_base = env::var("HOSTFIX_RAW_BASE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "https://raw.githubusercontent.com".to_string());

        let token = env::var("GITHUB_TOKEN")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| env::var("GH_TOKEN").ok().filter(|v| !v.trim().is_empty()));

        Self {
            owner,
            name,
            branch,
            api_base: api_base.trim_end_matches('/').to_string(),
            raw_base: raw_base.trim_end_matches('/').to_string(),
            token,
        }
    }

    pub fn source_url(&self) -> String {
        if self.owner == REPO_OWNER && self.name == REPO_NAME {
            SOURCE_URL.to_string()
        } else {
            format!("https://github.com/{}/{}", self.owner, self.name)
        }
    }

    pub fn lists_url(&self) -> String {
        if self.owner == REPO_OWNER && self.name == REPO_NAME {
            format!("{SOURCE_URL}/tree/{}/{}", self.branch, REPO_LISTS_PATH)
        } else {
            format!(
                "{}/tree/{}/{}",
                self.source_url(),
                self.branch,
                REPO_LISTS_PATH
            )
        }
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(90))
            .user_agent(&format!("hostfix/{APP_VERSION}"))
            .build()
    }

    fn apply_auth(&self, request: ureq::Request) -> ureq::Request {
        match &self.token {
            Some(token) => request.set("Authorization", &format!("Bearer {token}")),
            None => request,
        }
    }

    pub fn contents_api_url(&self) -> String {
        format!(
            "{}/repos/{}/{}/contents/{}?ref={}",
            self.api_base,
            self.owner,
            self.name,
            encode_path(REPO_LISTS_PATH),
            encode_segment(&self.branch)
        )
    }

    pub fn raw_url(&self, repo_path: &str) -> String {
        format!(
            "{}/{}/{}/{}/{}",
            self.raw_base,
            encode_segment(&self.owner),
            encode_segment(&self.name),
            encode_segment(&self.branch),
            encode_path(repo_path)
        )
    }

    /// Lists regular files in `config/zapret/lists` through the GitHub
    /// Contents API. Sub-directories are ignored because zapret list folders
    /// are flat.
    pub fn list_files(&self) -> Result<Vec<RemoteFile>, String> {
        let url = self.contents_api_url();
        let request = self
            .agent()
            .get(&url)
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28");
        let response = self
            .apply_auth(request)
            .call()
            .map_err(|err| describe_ureq_error("GitHub Contents API", err))?;
        let bytes = read_limited(response.into_reader(), MAX_API_BYTES)
            .map_err(|e| format!("Failed to read GitHub Contents API response: {e}"))?;
        let entries: Vec<ContentEntry> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Unexpected GitHub Contents API response: {e}"))?;

        let mut files = Vec::new();
        for entry in entries {
            if entry.kind != "file" {
                continue;
            }
            let name = validate_remote_name(&entry.name)?;
            files.push(RemoteFile {
                name,
                repo_path: entry.path,
                size: entry.size,
            });
        }
        files.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.name.cmp(&b.name))
        });
        if files.is_empty() {
            return Err(format!(
                "The repository folder '{}' does not contain any files.",
                REPO_LISTS_PATH
            ));
        }
        Ok(files)
    }

    pub fn download(&self, file: &RemoteFile) -> Result<Vec<u8>, String> {
        let url = self.raw_url(&file.repo_path);
        let response = self
            .agent()
            .get(&url)
            .set("Accept", "application/octet-stream")
            .set("Cache-Control", "no-cache")
            .call()
            .map_err(|err| describe_ureq_error("download", err))?;
        let bytes = read_limited(response.into_reader(), MAX_FILE_BYTES)
            .map_err(|e| format!("Failed to read '{url}': {e}"))?;
        Ok(bytes)
    }
}

fn read_limited<R: Read>(reader: R, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > limit {
        return Err(format!("Response is larger than the {} byte limit.", limit));
    }
    Ok(data)
}

fn describe_ureq_error(context: &str, err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, response) => {
            let text = response.status_text().to_string();
            format!("{context} returned HTTP {code} {text}")
        }
        ureq::Error::Transport(transport) => format!("{context} request failed: {transport}"),
    }
}

/// Remote entries must be plain file names; HostFix never writes nested paths
/// coming from the network into the zapret lists folder.
pub fn validate_remote_name(name: &str) -> Result<String, String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
        || name.chars().any(|c| c.is_control())
    {
        return Err(format!("Unsafe file name in repository listing: '{name}'"));
    }
    Ok(name.to_string())
}

pub fn encode_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_url_segments() {
        assert_eq!(encode_segment("main"), "main");
        assert_eq!(encode_segment("feature/a b"), "feature%2Fa%20b");
        assert_eq!(
            encode_path("config/zapret/lists/my list.txt"),
            "config/zapret/lists/my%20list.txt"
        );
    }

    #[test]
    fn rejects_unsafe_remote_names() {
        assert!(validate_remote_name("list-general.txt").is_ok());
        assert!(validate_remote_name("../evil.txt").is_err());
        assert!(validate_remote_name("sub/file.txt").is_err());
        assert!(validate_remote_name("C:evil.txt").is_err());
        assert!(validate_remote_name("").is_err());
    }

    #[test]
    fn builds_repository_urls() {
        let repo = Repository {
            owner: "WingerOpenSource".to_string(),
            name: "hostfix".to_string(),
            branch: "main".to_string(),
            api_base: "https://api.github.com".to_string(),
            raw_base: "https://raw.githubusercontent.com".to_string(),
            token: None,
        };
        assert_eq!(
            repo.contents_api_url(),
            "https://api.github.com/repos/WingerOpenSource/hostfix/contents/config/zapret/lists?ref=main"
        );
        assert_eq!(
            repo.raw_url("config/zapret/lists/list-general.txt"),
            "https://raw.githubusercontent.com/WingerOpenSource/hostfix/main/config/zapret/lists/list-general.txt"
        );
    }
}
