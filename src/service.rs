use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use crate::logger::Logger;

const SERVICE_NAME: &str = "zapret";
const SERVICE_REG_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\zapret";
const STRATEGY_VALUE: &str = "zapret-discord-youtube";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceOutcome {
    /// The Windows service does not exist; there is nothing to reinstall.
    SkippedNotInstalled,
    /// Non-Windows platform (only relevant for development builds).
    Unsupported,
    /// The existing service was stopped, re-registered and started.
    Reinstalled,
    /// The lists themselves were handled, but the service step failed.
    Failed(String),
}

impl ServiceOutcome {
    pub fn is_failure(&self) -> bool {
        matches!(self, ServiceOutcome::Failed(_))
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            ServiceOutcome::SkippedNotInstalled => "SKIPPED (service is not installed)",
            ServiceOutcome::Unsupported => "SKIPPED (not Windows)",
            ServiceOutcome::Reinstalled => "REINSTALLED",
            ServiceOutcome::Failed(_) => "FAILED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCommand {
    pub binary_name: String,
    pub binary_path: PathBuf,
    /// Arguments after `winws.exe` / `winws2.exe`, with all batch variables
    /// expanded. `--chdir` is prepended when the service is registered.
    pub args: String,
    pub warnings: Vec<String>,
}

impl ServiceCommand {
    pub fn bin_spec(&self) -> String {
        format!("\"{}\" --chdir {}", self.binary_path.display(), self.args)
    }
}

/// Best-effort automatic reinstallation of an already installed `zapret`
/// Windows service after zapret's `lists` folder has been changed.
///
/// The service is only touched if it already exists. Nothing here fails the
/// list installation itself: the outcome is returned and logged.
pub fn reinstall_if_installed(zapret_dir: &Path, logger: &mut Logger) -> ServiceOutcome {
    logger.step("Checking the 'zapret' Windows service for automatic reinstall");

    if !cfg!(windows) {
        logger.info("Not running on Windows; the zapret service reinstall was skipped.");
        return ServiceOutcome::Unsupported;
    }

    let exists = match service_exists() {
        Ok(value) => value,
        Err(err) => {
            logger.error(err.clone());
            return ServiceOutcome::Failed(err);
        }
    };
    if !exists {
        logger.info("Windows service 'zapret' is not installed. Service reinstall skipped.");
        return ServiceOutcome::SkippedNotInstalled;
    }

    logger.info("Windows service 'zapret' is installed. Preparing to reinstall it with the current lists.");

    if !is_elevated() {
        let err = "Administrator privileges are required to reinstall the 'zapret' service. Lists were updated, but the service was not restarted. Run HostFix from an elevated terminal (Run as administrator).".to_string();
        logger.error(&err);
        return ServiceOutcome::Failed(err);
    }

    let strategy_name = match read_installed_strategy(logger) {
        Ok(name) => name,
        Err(err) => {
            logger.error(&err);
            return ServiceOutcome::Failed(err);
        }
    };
    logger.info(format!(
        "Currently installed service strategy (from registry): {}",
        strategy_name
    ));

    if let Err(err) = validate_strategy_name(&strategy_name) {
        logger.error(&err);
        return ServiceOutcome::Failed(err);
    }
    let strategy_path = zapret_dir.join(&strategy_name);
    if !strategy_path.is_file() {
        let err = format!(
            "The installed strategy '{}' was not found in '{}'. Start service.bat in zapret and reinstall the service manually.",
            strategy_name,
            zapret_dir.display()
        );
        logger.error(&err);
        return ServiceOutcome::Failed(err);
    }

    let command = match build_service_command(zapret_dir, &strategy_path) {
        Ok(command) => command,
        Err(err) => {
            logger.error(&err);
            return ServiceOutcome::Failed(err);
        }
    };
    for warning in &command.warnings {
        logger.warn(warning);
    }
    logger.info(format!("Service binary: {}", command.binary_path.display()));
    logger.info(format!(
        "Strategy '{}' parsed successfully ({} characters of winws arguments).",
        strategy_name,
        command.args.len()
    ));

    match reinstall_service(zapret_dir, &strategy_name, &command, logger) {
        Ok(()) => {
            logger.ok(format!(
                "Windows service 'zapret' was reinstalled and started using strategy '{}'.",
                strategy_name
            ));
            ServiceOutcome::Reinstalled
        }
        Err(err) => {
            logger.error(err.clone());
            ServiceOutcome::Failed(err)
        }
    }
}

fn service_exists() -> Result<bool, String> {
    let (code, output) = run_command("sc.exe", &["query".into(), SERVICE_NAME.into()])?;
    match code {
        0 => Ok(true),
        // 1060 = ERROR_SERVICE_DOES_NOT_EXIST
        1060 => Ok(false),
        _ => Err(format!(
            "Could not query the 'zapret' service (sc.exe exit code {code}): {}",
            output_summary(&output)
        )),
    }
}

fn is_elevated() -> bool {
    match Command::new("whoami").args(["/groups"]).output() {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            // S-1-16-12288 = High Mandatory Level, S-1-16-16384 = System.
            text.contains("S-1-16-12288") || text.contains("S-1-16-16384")
        }
        Err(_) => false,
    }
}

fn read_installed_strategy(logger: &mut Logger) -> Result<String, String> {
    let (code, output) = run_command(
        "reg.exe",
        &[
            "query".into(),
            SERVICE_REG_KEY.into(),
            "/v".into(),
            STRATEGY_VALUE.into(),
        ],
    )?;
    if code != 0 {
        logger.warn(format!(
            "reg.exe query returned exit code {code}: {}",
            output_summary(&output)
        ));
        return Err(format!(
            "Could not determine the strategy used by the 'zapret' service (registry value '{STRATEGY_VALUE}' is missing). Run service.bat -> Install Service (Reinstall Service) once, then try again."
        ));
    }
    parse_reg_sz(&output).ok_or_else(|| {
        format!(
            "Registry value '{STRATEGY_VALUE}' was found, but its data could not be parsed from reg.exe output."
        )
    })
}

pub fn parse_reg_sz(output: &str) -> Option<String> {
    for line in output.lines() {
        let upper = line.to_ascii_uppercase();
        if let Some(index) = upper.find("REG_SZ") {
            let value = line[index + "REG_SZ".len()..]
                .trim()
                .trim_matches('"')
                .trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn validate_strategy_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.chars().any(|c| c.is_control())
        || !name.to_ascii_lowercase().ends_with(".bat")
    {
        return Err(format!(
            "The installed strategy name '{}' is not a valid batch file name.",
            name
        ));
    }
    Ok(())
}

fn reinstall_service(
    _zapret_dir: &Path,
    strategy_name: &str,
    command: &ServiceCommand,
    logger: &mut Logger,
) -> Result<(), String> {
    logger.info("Stopping the existing 'zapret' service...");
    let (code, output) = run_command("sc.exe", &["stop".into(), SERVICE_NAME.into()])?;
    if code != 0 && code != 1060 && code != 1062 {
        return Err(format!(
            "Could not stop the 'zapret' service (sc.exe exit code {code}): {}",
            output_summary(&output)
        ));
    }

    logger.info("Removing the old 'zapret' service registration...");
    let (code, output) = run_command("sc.exe", &["delete".into(), SERVICE_NAME.into()])?;
    if code != 0 && code != 1060 {
        return Err(format!(
            "Could not delete the old 'zapret' service (sc.exe exit code {code}): {}",
            output_summary(&output)
        ));
    }
    logger.action("SERVICE   sc.exe delete zapret");

    // sc delete only marks a running service for deletion. Wait until the
    // service object is really gone before creating it again.
    let mut gone = false;
    for _ in 0..60 {
        let (query_code, _) =
            run_command("sc.exe", &["query".into(), SERVICE_NAME.into()])?;
        if query_code != 0 {
            gone = true;
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    if !gone {
        return Err(
            "The old 'zapret' service did not stop within 15 seconds. It is still registered for deletion; restart Windows or stop it manually and try again."
                .to_string(),
        );
    }

    logger.info(format!(
        "Registering service 'zapret' with strategy '{}'...",
        strategy_name
    ));
    let bin_spec = command.bin_spec();
    let (code, output) = run_command(
        "sc.exe",
        &[
            "create".into(),
            SERVICE_NAME.into(),
            "binPath=".into(),
            bin_spec.into(),
            "DisplayName=".into(),
            "zapret".into(),
            "start=".into(),
            "auto".into(),
        ],
    )?;
    if code != 0 {
        return Err(format!(
            "Could not register the 'zapret' service (sc.exe exit code {code}): {}",
            output_summary(&output)
        ));
    }
    logger.action(format!(
        "SERVICE   Registered zapret (binary: {}, args: {} chars, start: auto)",
        command.binary_path.display(),
        command.args.len()
    ));

    let (code, output) = run_command(
        "sc.exe",
        &[
            "description".into(),
            SERVICE_NAME.into(),
            "Zapret DPI bypass software (managed by HostFix)".into(),
        ],
    )?;
    if code != 0 {
        logger.warn(format!(
            "Service was registered, but its description could not be set (exit code {code}): {}",
            output_summary(&output)
        ));
    }

    let (code, output) = run_command(
        "reg.exe",
        &[
            "add".into(),
            SERVICE_REG_KEY.into(),
            "/v".into(),
            STRATEGY_VALUE.into(),
            "/t".into(),
            "REG_SZ".into(),
            "/d".into(),
            strategy_name.into(),
            "/f".into(),
        ],
    )?;
    if code == 0 {
        logger.action(format!(
            "SERVICE   Stored strategy name '{}' in the service registry key",
            strategy_name
        ));
    } else {
        logger.warn(format!(
            "Service was registered, but the strategy name could not be saved to the registry (exit code {code}): {}",
            output_summary(&output)
        ));
    }

    logger.info("Starting the 'zapret' service...");
    let (code, output) = run_command("sc.exe", &["start".into(), SERVICE_NAME.into()])?;
    if code != 0 {
        return Err(format!(
            "The 'zapret' service was registered but could not be started (sc.exe exit code {code}): {}",
            output_summary(&output)
        ));
    }
    Ok(())
}

fn run_command(program: &str, args: &[OsString]) -> Result<(i32, String), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to run {program}: {e}"))?;
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut text = stdout.trim().to_string();
    let stderr = stderr.trim();
    if !stderr.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(stderr);
    }
    Ok((code, text))
}

fn output_summary(text: &str) -> String {
    let joined = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    if joined.is_empty() {
        "(no output)".to_string()
    } else if joined.chars().count() > 700 {
        let mut shortened: String = joined.chars().take(700).collect();
        shortened.push_str("...");
        shortened
    } else {
        joined
    }
}

/// Reads the strategy `.bat` and the optional Flowseal settings files
/// (`utils/game_filter.enabled`, `utils/youtube_ws.enabled`), then expands all
/// placeholders that Flowseal's `service.bat` expands during installation.
pub fn build_service_command(
    zapret_dir: &Path,
    strategy_path: &Path,
) -> Result<ServiceCommand, String> {
    let bat_bytes = fs::read(strategy_path)
        .map_err(|e| format!("Cannot read strategy '{}': {e}", strategy_path.display()))?;
    let bat_text = String::from_utf8_lossy(&bat_bytes);
    let bat_text = bat_text.strip_prefix('\u{feff}').unwrap_or(&bat_text);

    let (binary_name, raw_args) = extract_winws_command(bat_text)?;

    let game_filter = load_game_filter(zapret_dir)?;
    let youtube_ws = load_youtube_ws(zapret_dir)?;

    let mut warnings = Vec::new();
    let args = expand_placeholders(
        &raw_args,
        zapret_dir,
        &game_filter,
        &youtube_ws,
        &mut warnings,
    );
    if args.trim().is_empty() {
        return Err(format!(
            "Strategy '{}' has an empty winws command line.",
            strategy_path.display()
        ));
    }

    let binary_path = zapret_dir.join("bin").join(&binary_name);
    if !binary_path.is_file() {
        return Err(format!(
            "Service binary '{}' referenced by strategy '{}' was not found.",
            binary_path.display(),
            strategy_path.display()
        ));
    }

    Ok(ServiceCommand {
        binary_name,
        binary_path,
        args,
        warnings,
    })
}

/// Extracts the executable name (`winws.exe` or `winws2.exe`) and the complete
/// multi-line command line that follows it in a Flowseal strategy `.bat`.
pub fn extract_winws_command(bat_text: &str) -> Result<(String, String), String> {
    let mut collecting = false;
    let mut binary_name: Option<String> = None;
    let mut fragments: Vec<String> = Vec::new();
    let mut continued = false;

    for raw_line in bat_text.lines() {
        let line = raw_line.trim();

        if !collecting {
            let starts_with_start = line
                .get(..6)
                .map(|prefix| prefix.eq_ignore_ascii_case("start "))
                .unwrap_or(false);
            if !starts_with_start {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            let pos2 = lower.find("winws2.exe");
            let pos1 = lower.find("winws.exe");
            let (index, token) = match (pos2, pos1) {
                (Some(a), Some(b)) if b < a => (b, "winws.exe"),
                (Some(a), _) => (a, "winws2.exe"),
                (None, Some(b)) => (b, "winws.exe"),
                (None, None) => continue,
            };

            let mut tail = &line[index + token.len()..];
            // In quoted paths ("%BIN%winws2.exe") the closing quote directly
            // follows the executable name; Flowseal's parser strips it too.
            if let Some(rest) = tail.strip_prefix('"') {
                tail = rest;
            }

            binary_name = Some(token.to_string());
            collecting = true;
            continued = push_fragment(tail, &mut fragments);
            if !continued {
                break;
            }
        } else {
            // cmd's `for /f` loop in Flowseal's service.bat skips empty lines,
            // and strategy files often contain a blank line after the first
            // continued `start ... ^` line.
            if line.is_empty() {
                continue;
            }
            continued = push_fragment(line, &mut fragments);
            if !continued {
                break;
            }
        }
    }

    let Some(binary_name) = binary_name else {
        return Err(
            "No 'start ... winws.exe' or 'start ... winws2.exe' command was found in the strategy batch file."
                .to_string(),
        );
    };
    if continued {
        return Err(format!(
            "The winws command line in the strategy is incomplete (line continuation '^' without a following line)."
        ));
    }

    let args = fragments
        .into_iter()
        .filter(|fragment| !fragment.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok((binary_name, args))
}

fn push_fragment(fragment: &str, output: &mut Vec<String>) -> bool {
    let trimmed = fragment.trim();
    let lower_ends_caret = trimmed.ends_with('^');
    if lower_ends_caret {
        let without = trimmed[..trimmed.len() - 1].trim_end();
        output.push(without.to_string());
        true
    } else {
        output.push(trimmed.to_string());
        false
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct GameFilterVars {
    all: String,
    tcp: String,
    udp: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct YoutubeWsVars {
    options: String,
    profile: String,
}

fn load_game_filter(zapret_dir: &Path) -> Result<GameFilterVars, String> {
    let path = zapret_dir.join("utils").join("game_filter.enabled");
    let text = read_optional_text(&path)?;
    Ok(parse_game_filter(text.as_deref()))
}

fn parse_game_filter(text: Option<&str>) -> GameFilterVars {
    let mut mode = "disabled".to_string();
    let mut tcp_range = "1024-65535".to_string();
    let mut udp_range = "1024-65535".to_string();
    let mut tcp_candidate: Option<String> = None;
    let mut udp_candidate: Option<String> = None;

    if let Some(text) = text {
        for raw in text.lines() {
            let line = raw.trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "mode" => mode = value.to_ascii_lowercase(),
                "all" => mode = "all".to_string(),
                "tcp" => tcp_candidate = Some(value.to_string()),
                "udp" => udp_candidate = Some(value.to_string()),
                _ => {}
            }
        }
    }

    if let Some(candidate) = tcp_candidate {
        if is_valid_port_spec(&candidate) {
            tcp_range = candidate;
        }
    }
    if let Some(candidate) = udp_candidate {
        if is_valid_port_spec(&candidate) {
            udp_range = candidate;
        }
    }

    match mode.as_str() {
        "all" => GameFilterVars {
            all: tcp_range.clone(),
            tcp: tcp_range,
            udp: udp_range,
        },
        "tcp" => GameFilterVars {
            all: tcp_range.clone(),
            tcp: tcp_range,
            udp: "12".to_string(),
        },
        "udp" => GameFilterVars {
            all: udp_range.clone(),
            tcp: "12".to_string(),
            udp: udp_range,
        },
        _ => GameFilterVars {
            all: "12".to_string(),
            tcp: "12".to_string(),
            udp: "12".to_string(),
        },
    }
}

/// Matches Flowseal's validation: comma-separated ports or `start-end`, each
/// value in 1..=65535, no leading zero, start <= end.
pub fn is_valid_port_spec(spec: &str) -> bool {
    if spec.trim().is_empty() {
        return false;
    }
    spec.split(',').all(|item| {
        let item = item.trim();
        let parts: Vec<&str> = item.split('-').collect();
        if parts.is_empty() || parts.len() > 2 {
            return false;
        }
        let mut numbers = [0u32; 2];
        for (index, part) in parts.iter().enumerate() {
            if part.is_empty()
                || part.len() > 5
                || part.starts_with('0')
                || !part.bytes().all(|b| b.is_ascii_digit())
            {
                return false;
            }
            let Ok(value) = part.parse::<u32>() else {
                return false;
            };
            if value == 0 || value > 65535 {
                return false;
            }
            numbers[index] = value;
        }
        let end = if parts.len() == 2 {
            numbers[1]
        } else {
            numbers[0]
        };
        numbers[0] <= end
    })
}

fn load_youtube_ws(zapret_dir: &Path) -> Result<YoutubeWsVars, String> {
    let path = zapret_dir.join("utils").join("youtube_ws.enabled");
    let text = read_optional_text(&path)?;
    Ok(parse_youtube_ws(text.as_deref()))
}

fn parse_youtube_ws(text: Option<&str>) -> YoutubeWsVars {
    // Flowseal creates youtube_ws.enabled with ws-disorder when it is absent.
    let requested = match text {
        None => "ws-disorder".to_string(),
        Some(text) => {
            let mut requested: Option<String> = None;
            for raw in text.lines() {
                let line = raw.trim().to_ascii_lowercase();
                let Some(value) = line.strip_prefix("mode=") else {
                    continue;
                };
                let valid = !value.is_empty()
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                if valid {
                    requested = Some(value.to_string());
                }
            }
            requested.unwrap_or_default()
        }
    };

    match requested.as_str() {
        "disabled" => YoutubeWsVars::default(),
        "ws-fake" => YoutubeWsVars {
            options: "--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@\"..\\lua\\wssize-retry.lua\" --blob=gz:0x00000000".to_string(),
            profile: youtube_profile(
                "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero",
            ),
        },
        "ws-disorder" => YoutubeWsVars {
            options: "--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@\"..\\lua\\wssize-retry.lua\"".to_string(),
            profile: youtube_profile("--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero"),
        },
        "ws-disorder2" => YoutubeWsVars {
            options: "--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@\"..\\lua\\wssize-retry.lua\"".to_string(),
            profile: youtube_profile(
                "--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero",
            ),
        },
        // Unknown or malformed mode is treated as disabled, like Flowseal.
        _ => YoutubeWsVars::default(),
    }
}

fn youtube_profile(actions: &str) -> String {
    format!(
        "--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --lua-desync=wssize_first_retry --lua-desync=wssize_fixer:wsize=1:scale=1 --payload=tls_client_hello {actions} --new"
    )
}

fn read_optional_text(path: &Path) -> Result<Option<String>, String> {
    match fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            Ok(Some(text.to_string()))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("Cannot read '{}': {err}", path.display())),
    }
}

fn expand_placeholders(
    raw_args: &str,
    zapret_dir: &Path,
    game_filter: &GameFilterVars,
    youtube_ws: &YoutubeWsVars,
    warnings: &mut Vec<String>,
) -> String {
    let root_with_separator = format!("{}\\", zapret_dir.display());
    let mut args = raw_args.to_string();

    let replacements: [(&str, &str); 11] = [
        ("%BIN%", ".\\"),
        ("%LISTS%", "..\\lists\\"),
        ("%LUA%", "..\\lua\\"),
        ("%~dp0", &root_with_separator),
        ("%GameFilterTCP%", &game_filter.tcp),
        ("%GameFilterUDP%", &game_filter.udp),
        ("%GameFilter%", &game_filter.all),
        ("%YoutubeWSOptions%", &youtube_ws.options),
        ("%YoutubeWSProfile%", &youtube_ws.profile),
        ("%QUOTE%", "\""),
        (
            "%GITHUB_VERSION_URL%",
            "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/.service/version.txt",
        ),
    ];

    for (token, value) in replacements {
        if args.contains(token) {
            args = args.replace(token, value);
        }
    }

    for unknown in find_remaining_batch_placeholders(&args) {
        warnings.push(format!(
            "Strategy uses a batch variable HostFix does not expand: {unknown} (left as-is)."
        ));
    }

    // Collapse accidental repeated spaces between arguments, but never touch
    // characters inside quoted values.
    collapse_spaces_outside_quotes(&args)
}

fn find_remaining_batch_placeholders(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0;
    while let Some(open_rel) = text[start..].find('%') {
        let open = start + open_rel;
        let rest = &text[open + 1..];
        let Some(close_rel) = rest.find('%') else {
            // A lone percent sign (for example inside a payload) is valid;
            // only a pair like %NAME% looks like an unexpanded variable.
            break;
        };
        let name = &rest[..close_rel];
        let looks_like_variable = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'~');
        if looks_like_variable {
            let placeholder = format!("%{name}%");
            if !result.contains(&placeholder) {
                result.push(placeholder);
            }
            start = open + 1 + close_rel + 1;
        } else {
            // This '%' was not the start of a variable name; continue right
            // after it so "%UNKNOWN%" is still found after a literal percent.
            start = open + 1;
        }
    }
    result
}

fn collapse_spaces_outside_quotes(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_quotes = false;
    let mut previous_space = false;

    for ch in text.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                result.push(ch);
                previous_space = false;
            }
            ' ' | '\t' | '\r' | '\n' if !in_quotes => {
                if !previous_space && !result.is_empty() {
                    result.push(' ');
                    previous_space = true;
                }
            }
            _ => {
                result.push(ch);
                previous_space = false;
            }
        }
    }
    result.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_BAT: &str = r#"@echo off
set "BIN=%~dp0bin\"
set "LISTS=%~dp0lists\"
set "LUA=%~dp0lua\"
cd /d %BIN%

start "zapret: %~n0" /min "%BIN%winws2.exe" --wf-tcp-out=80,443,2053,2083,2087,2096,8443,%GameFilterTCP% --wf-udp-out=443,19294-19344,50000-50100,%GameFilterUDP% %YoutubeWSOptions% ^

--lua-init=@"%LUA%blobs.lua" ^
--lua-init=@"%LUA%zapret-lib.lua" ^
--ipset-exclude="%LISTS%ipset-exclude.txt" ^
%YoutubeWSProfile% ^
--hostlist="%LISTS%list-general.txt" ^
--lua-desync=multisplit:pos=1:seqovl=681 ^
--new
"#;

    #[test]
    fn extracts_multiline_winws_command() {
        let (binary, args) = extract_winws_command(SAMPLE_BAT).unwrap();
        assert_eq!(binary, "winws2.exe");
        assert!(!args.contains('^'));
        assert!(!args.starts_with('"'));
        assert!(args.starts_with("--wf-tcp-out=80,443,2053,2083,2087,2096,8443,%GameFilterTCP%"));
        assert!(args.ends_with("--lua-desync=multisplit:pos=1:seqovl=681 --new"));
        assert!(args.contains("--lua-init=@\"%LUA%blobs.lua\""));
    }

    #[test]
    fn expands_placeholders_with_game_filter_and_youtube_ws() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("utils")).unwrap();
        fs::write(root.join("bin").join("winws2.exe"), b"MZ").unwrap();
        fs::write(
            root.join("utils").join("game_filter.enabled"),
            "mode=all\ntcp=2000-3000\nudp=4000-5000\n",
        )
        .unwrap();
        fs::write(
            root.join("utils").join("youtube_ws.enabled"),
            "mode=ws-fake\n",
        )
        .unwrap();
        let bat = root.join("general (ALT).bat");
        fs::write(&bat, SAMPLE_BAT).unwrap();

        let command = build_service_command(root, &bat).unwrap();
        assert_eq!(command.binary_name, "winws2.exe");
        assert_eq!(command.binary_path, root.join("bin").join("winws2.exe"));
        assert!(command.warnings.is_empty(), "{:?}", command.warnings);
        assert!(command
            .args
            .starts_with("--wf-tcp-out=80,443,2053,2083,2087,2096,8443,2000-3000 --wf-udp-out=443,19294-19344,50000-50100,4000-5000 --wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@\"..\\lua\\wssize-retry.lua\" --blob=gz:0x00000000 --lua-init=@\"..\\lua\\blobs.lua\""));
        assert!(command
            .args
            .contains("--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com"));
        assert!(command
            .args
            .contains("--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5"));
        assert!(command.args.contains("--hostlist=\"..\\lists\\list-general.txt\""));
        assert!(command.args.contains("--ipset-exclude=\"..\\lists\\ipset-exclude.txt\""));
        assert!(!command.args.contains('%'));
        assert!(command.bin_spec().starts_with('"'));
        assert!(command.bin_spec().contains("\" --chdir --wf-tcp-out="));
    }

    #[test]
    fn defaults_match_flowseal_when_settings_files_are_missing() {
        let game = parse_game_filter(None);
        assert_eq!(game.all, "12");
        assert_eq!(game.tcp, "12");
        assert_eq!(game.udp, "12");

        let yt = parse_youtube_ws(None);
        assert!(yt.options.contains("--wf-tcp-empty=1"));
        assert!(yt.profile.contains("multidisorder:pos=1,midsld-1:ip_id=zero"));
    }

    #[test]
    fn respects_disabled_game_and_youtube_ws_modes() {
        let game = parse_game_filter(Some("mode=disabled\ntcp=2000-3000\nudp=4000-5000\n"));
        assert_eq!(game.all, "12");
        assert_eq!(game.tcp, "12");
        assert_eq!(game.udp, "12");

        let game = parse_game_filter(Some("mode=tcp\ntcp=2000-3000\nudp=4000-5000\n"));
        assert_eq!(game.all, "2000-3000");
        assert_eq!(game.tcp, "2000-3000");
        assert_eq!(game.udp, "12");

        let game = parse_game_filter(Some("mode=udp\ntcp=2000-3000\nudp=4000-5000\n"));
        assert_eq!(game.all, "4000-5000");
        assert_eq!(game.tcp, "12");
        assert_eq!(game.udp, "4000-5000");

        let yt = parse_youtube_ws(Some("mode=disabled\n"));
        assert!(yt.options.is_empty());
        assert!(yt.profile.is_empty());

        let yt = parse_youtube_ws(Some("mode=ws-disorder2\n"));
        assert!(yt.profile.contains("endhost-3"));
        assert!(!yt.options.contains("--blob"));
    }

    #[test]
    fn invalid_game_filter_ranges_fall_back_and_unknown_modes_are_ignored() {
        assert!(is_valid_port_spec("80,443,8000-9000"));
        assert!(is_valid_port_spec("1-65535"));
        assert!(!is_valid_port_spec("0"));
        assert!(!is_valid_port_spec("080"));
        assert!(!is_valid_port_spec("5000-4000"));
        assert!(!is_valid_port_spec("70000"));
        assert!(!is_valid_port_spec("80,"));

        let game = parse_game_filter(Some("mode=tcp\ntcp=5000-4000\nudp=4000-5000\n"));
        assert_eq!(game.tcp, "1024-65535");
        assert_eq!(game.udp, "12");

        let yt = parse_youtube_ws(Some("mode=unknown-mode\n"));
        assert!(yt.options.is_empty());
        assert!(yt.profile.is_empty());
    }

    #[test]
    fn parses_registry_output_and_strategy_names() {
        let output = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\zapret\r\n    zapret-discord-youtube    REG_SZ    general (ALT2).bat\r\n";
        assert_eq!(parse_reg_sz(output).as_deref(), Some("general (ALT2).bat"));
        assert!(parse_reg_sz("nothing here").is_none());

        assert!(validate_strategy_name("general.bat").is_ok());
        assert!(validate_strategy_name("general (ALT2).bat").is_ok());
        assert!(validate_strategy_name("../evil.bat").is_err());
        assert!(validate_strategy_name("C:\\evil.bat").is_err());
        assert!(validate_strategy_name("service.bat").is_ok());
        assert!(validate_strategy_name("not-a-bat.txt").is_err());
    }

    #[test]
    fn older_winws_executable_is_supported_and_missing_command_is_reported() {
        let bat = "start \"zapret\" /min \"%BIN%winws.exe\" --wf-tcp-out=443 ^\n--new\n";
        let (binary, args) = extract_winws_command(bat).unwrap();
        assert_eq!(binary, "winws.exe");
        assert_eq!(args, "--wf-tcp-out=443 --new");

        let err = extract_winws_command("@echo off\necho nothing\n").unwrap_err();
        assert!(err.contains("No 'start ... winws"));
    }

    #[test]
    fn unknown_batch_variables_produce_warning_but_are_kept() {
        let gf = parse_game_filter(None);
        let yt = YoutubeWsVars::default();
        let mut warnings = Vec::new();
        let args = expand_placeholders(
            "--foo=%UNKNOWN_VAR% --bar=100%",
            Path::new(r"C:\zapret"),
            &gf,
            &yt,
            &mut warnings,
        );
        assert_eq!(args, "--foo=%UNKNOWN_VAR% --bar=100%");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("%UNKNOWN_VAR%"));
    }
}
