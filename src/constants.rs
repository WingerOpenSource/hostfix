pub const APP_NAME: &str = "HostFix";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const REPO_OWNER: &str = "WingerOpenSource";
pub const REPO_NAME: &str = "hostfix";
pub const REPO_BRANCH: &str = "main";
pub const REPO_LISTS_PATH: &str = "config/zapret/lists";

pub const SOURCE_URL: &str = "https://github.com/WingerOpenSource/hostfix";
pub const ZAPRET_URL: &str = "https://github.com/Flowseal/zapret-discord-youtube";

/// Files that are used if the GitHub Contents API is temporarily unavailable
/// (for example, because of an unauthenticated rate limit). Raw downloads are
/// still fetched from the repository, so the fallback only replaces listing.
pub const FALLBACK_LIST_FILES: &[&str] = &[
    "ipset-all.txt",
    "ipset-all.txt.backup",
    "ipset-exclude-user.txt",
    "ipset-exclude.txt",
    "list-exclude-user.txt",
    "list-exclude.txt",
    "list-general-user.txt",
    "list-general.txt",
    "list-google.txt",
];
