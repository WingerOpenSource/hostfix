use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::Command;

use colored::Colorize;

use crate::config::{AppConfig, InstallState};
use crate::constants::{APP_NAME, APP_VERSION, SOURCE_URL};
use crate::installer::{self, InstallReport, RollbackReport};
use crate::logger::Logger;
use crate::paths::{paths_equal, resolve_folder_input, validate_zapret_dir, AppPaths};
use crate::remote::Repository;
use crate::service::{self, ServiceOutcome};
use crate::ui::{self, Tone};

pub struct App {
    paths: AppPaths,
    logger: Logger,
    config: AppConfig,
    repo: Repository,
    errors: usize,
}

impl App {
    pub fn new(
        paths: AppPaths,
        logger: Logger,
        config: AppConfig,
        repo: Repository,
    ) -> Self {
        Self {
            paths,
            logger,
            config,
            repo,
            errors: 0,
        }
    }

    pub fn run(&mut self) -> i32 {
        self.logger.info(format!(
            "{} v{} started",
            APP_NAME, APP_VERSION
        ));
        self.logger
            .action(format!("DATA      {}", self.paths.data_dir.display()));
        self.logger.info(format!(
            "Repository: {} (branch '{}')",
            self.repo.source_url(),
            self.repo.branch
        ));
        if let Ok(exe) = std::env::current_exe() {
            self.logger
                .action(format!("EXE       {}", exe.display()));
        }

        let mut first_render = true;

        loop {
            // In an interactive terminal the screen is refreshed before every
            // menu. With piped input the banner is printed once so that
            // captured output stays readable.
            if first_render || io::stdout().is_terminal() {
                ui::clear_screen_if_tty();
                self.print_home();
            }
            first_render = false;

            let Some(choice) = ui::prompt("Select an option [1-5]") else {
                self.logger.info("Input closed; exiting.");
                break;
            };

            match choice.to_ascii_lowercase().as_str() {
                "1" => self.handle_install(),
                "2" => self.handle_remove(),
                "3" => self.handle_settings(),
                "4" => self.handle_open_source(),
                "5" | "q" | "exit" => {
                    self.logger.info("Exit selected.");
                    break;
                }
                _ => {
                    ui::print_input_error("Invalid option. Enter a number from 1 to 5.");
                }
            }
        }

        self.finish();
        if self.errors > 0 {
            1
        } else {
            0
        }
    }

    fn print_home(&self) {
        ui::print_banner();

        let folder_value = match &self.config.zapret_dir {
            Some(path) => path.display().to_string(),
            None => "not configured yet".to_string(),
        };
        let folder_tone = if self.config.zapret_dir.is_some() {
            Tone::Info
        } else {
            Tone::Warn
        };
        ui::print_status_line("Zapret folder", &folder_value, folder_tone);

        match InstallState::load(&self.paths.state_file) {
            Ok(Some(state)) => ui::print_status_line(
                "HostFix lists",
                &format!("installed in {}", state.target_dir.display()),
                Tone::Ok,
            ),
            Ok(None) => ui::print_status_line("HostFix lists", "not installed", Tone::Plain),
            Err(_) => ui::print_status_line(
                "HostFix lists",
                "state file is unreadable (see log after an action)",
                Tone::Warn,
            ),
        }

        ui::menu_box(
            "MAIN MENU",
            &[
                ("1", "Install service"),
                ("2", "Remove service"),
                ("3", "Settings"),
                ("4", "Open source code"),
                ("5", "Exit"),
            ],
        );
    }

    fn handle_install(&mut self) {
        ui::menu_box(
            "INSTALL SERVICE  /  SELECT SERVICE",
            &[
                ("1", "zapret  (Flowseal/zapret-discord-youtube)"),
                ("0", "Back"),
            ],
        );

        loop {
            let Some(choice) = ui::prompt("Select a service [1] or 0 to go back") else {
                self.logger
                    .info("Input closed; install cancelled before selection.");
                return;
            };
            match choice.as_str() {
                "1" => break,
                "0" => {
                    self.logger.info("Install cancelled: no service selected.");
                    return;
                }
                _ => ui::print_input_error("Invalid option. Enter 1 for zapret or 0 to go back."),
            }
        }

        self.logger.action("SELECT    Service: zapret");

        let Some(zapret_dir) = self.choose_zapret_folder(true) else {
            return;
        };

        if let Err(err) = self.remember_folder(&zapret_dir, true) {
            self.logger.error(&err);
            self.errors += 1;
        }

        let result = installer::install(&self.repo, &self.paths, &zapret_dir, &mut self.logger);

        match result {
            Ok(report) => {
                let outcome =
                    service::reinstall_if_installed(&report.target_dir, &mut self.logger);
                if outcome.is_failure() {
                    self.errors += 1;
                }
                self.print_install_summary(&report, &outcome);
            }
            Err(err) => {
                self.logger.error(format!("Installation failed: {err}"));
                self.errors += 1;
                ui::section("INSTALLATION SUMMARY");
                ui::print_status_line(
                    "Result",
                    "INSTALLATION FAILED - see the errors above",
                    Tone::Error,
                );
            }
        }

        ui::print_log_location(self.logger.path());
        ui::pause_if_interactive();
    }

    fn handle_remove(&mut self) {
        ui::section("REMOVE SERVICE");
        self.logger.step("Remove service selected");

        match installer::rollback(&self.paths, &mut self.logger) {
            Ok(Some(report)) => {
                let outcome =
                    service::reinstall_if_installed(&report.target_dir, &mut self.logger);
                if outcome.is_failure() {
                    self.errors += 1;
                }
                self.print_rollback_summary(&report, &outcome);
            }
            Ok(None) => {
                ui::section("REMOVE SERVICE SUMMARY");
                ui::print_status_line(
                    "Result",
                    "NOTHING TO REMOVE - HostFix lists are not installed",
                    Tone::Warn,
                );
                ui::print_info(
                    "Only files installed by HostFix are removed. Your zapret folder was not changed.",
                );
            }
            Err(err) => {
                self.logger.error(format!("Remove failed: {err}"));
                self.errors += 1;
                ui::section("REMOVE SERVICE SUMMARY");
                ui::print_status_line("Result", "REMOVE FAILED - see the errors above", Tone::Error);
            }
        }

        ui::print_log_location(self.logger.path());
        ui::pause_if_interactive();
    }

    fn handle_settings(&mut self) {
        ui::section("SETTINGS");
        let current = match &self.config.zapret_dir {
            Some(path) => path.display().to_string(),
            None => "not configured yet".to_string(),
        };
        ui::print_status_line("Zapret folder", &current, Tone::Info);
        println!();
        ui::print_info("Enter a new zapret folder, press Enter to keep the current one, or 0 to go back.");

        loop {
            let Some(input) = ui::prompt("New zapret folder") else {
                self.logger.info("Input closed; settings unchanged.");
                return;
            };
            if input.is_empty() {
                self.logger.info("Settings unchanged.");
                break;
            }
            if input == "0" {
                self.logger.info("Settings cancelled.");
                break;
            }

            match resolve_folder_input(&input).and_then(|path| {
                validate_zapret_dir(&path)?;
                Ok(path)
            }) {
                Ok(path) => {
                    let unchanged = self
                        .config
                        .zapret_dir
                        .as_ref()
                        .map(|old| paths_equal(old, &path))
                        .unwrap_or(false);
                    if unchanged {
                        self.logger
                            .info(format!("Zapret folder is already set to {}", path.display()));
                        break;
                    }

                    let old = self
                        .config
                        .zapret_dir
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "(not set)".to_string());
                    self.config.zapret_dir = Some(path.clone());
                    match self.config.save(&self.paths.config_file) {
                        Ok(()) => {
                            self.logger.action(format!(
                                "SETTINGS  Zapret folder: {} -> {}",
                                old,
                                path.display()
                            ));
                            self.logger.ok(format!(
                                "Zapret folder saved: {}",
                                path.display()
                            ));
                        }
                        Err(err) => {
                            self.logger.error(err);
                            self.errors += 1;
                        }
                    }

                    if let Ok(Some(state)) = InstallState::load(&self.paths.state_file) {
                        if !paths_equal(&state.target_dir, &path) {
                            self.logger.warn(format!(
                                "An active HostFix installation still targets {}. 'Remove service' will restore that folder. Run Remove service before switching folders.",
                                state.target_dir.display()
                            ));
                        }
                    }
                    break;
                }
                Err(err) => {
                    ui::print_input_error(&err);
                    self.logger.warn(format!(
                        "Invalid zapret folder '{}': {}",
                        input, err
                    ));
                }
            }
        }

        ui::print_log_location(self.logger.path());
        ui::pause_if_interactive();
    }

    fn handle_open_source(&mut self) {
        ui::section("OPEN SOURCE CODE");
        self.logger.step("Open source code selected");
        self.logger.action(format!("OPEN      {SOURCE_URL}"));

        match open_in_browser(SOURCE_URL) {
            Ok(()) => self
                .logger
                .ok(format!("Opened {SOURCE_URL} in the default browser.")),
            Err(err) => {
                self.logger.error(format!(
                    "Could not open the source code page in a browser: {err}"
                ));
                ui::print_info(&format!("Open this URL manually: {SOURCE_URL}"));
                self.errors += 1;
            }
        }

        ui::print_log_location(self.logger.path());
        ui::pause_if_interactive();
    }

    /// Prompts for the zapret root. `allow_saved_default` shows the saved
    /// folder as the default for Install; Settings asks for a new path.
    fn choose_zapret_folder(&mut self, allow_saved_default: bool) -> Option<std::path::PathBuf> {
        loop {
            let saved = self
                .config
                .zapret_dir
                .clone()
                .filter(|_| allow_saved_default);

            let prompt = match &saved {
                Some(path) => format!(
                    "Zapret folder [{}] (Enter to keep, 0 to cancel)",
                    path.display()
                ),
                None => "Path to the zapret folder (0 to cancel)".to_string(),
            };

            let Some(input) = ui::prompt(&prompt) else {
                self.logger.info("Input closed; install cancelled.");
                return None;
            };
            if input == "0" {
                self.logger.info("Install cancelled by user.");
                return None;
            }

            let raw = if input.is_empty() {
                match &saved {
                    Some(path) => path.to_string_lossy().to_string(),
                    None => {
                        ui::print_input_error(
                            "Please enter a folder path, or 0 to cancel.",
                        );
                        continue;
                    }
                }
            } else {
                input.clone()
            };

            match resolve_folder_input(&raw).and_then(|path| {
                validate_zapret_dir(&path)?;
                Ok(path)
            }) {
                Ok(path) => {
                    self.logger
                        .info(format!("Selected zapret folder: {}", path.display()));
                    return Some(path);
                }
                Err(err) => {
                    ui::print_input_error(&err);
                    self.logger.warn(format!(
                        "Invalid zapret folder '{}': {}",
                        raw, err
                    ));
                }
            }
        }
    }

    fn remember_folder(&mut self, path: &Path, log_change: bool) -> Result<(), String> {
        let same = self
            .config
            .zapret_dir
            .as_ref()
            .map(|old| paths_equal(old, path))
            .unwrap_or(false);
        if same {
            return Ok(());
        }
        let old = self
            .config
            .zapret_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(not set)".to_string());
        self.config.zapret_dir = Some(path.to_path_buf());
        self.config.save(&self.paths.config_file)?;
        if log_change {
            self.logger.action(format!(
                "SETTINGS  Zapret folder: {} -> {}",
                old,
                path.display()
            ));
        }
        Ok(())
    }

    fn print_install_summary(&mut self, report: &InstallReport, outcome: &ServiceOutcome) {
        let service_failed = outcome.is_failure();
        let result_text = if service_failed {
            "LISTS INSTALLED, SERVICE REINSTALL FAILED"
        } else {
            "SUCCESS - lists installed"
        };

        ui::section("INSTALLATION SUMMARY");
        ui::print_status_line(
            "Result",
            result_text,
            if service_failed { Tone::Error } else { Tone::Ok },
        );
        ui::print_status_line(
            "Target",
            &report.target_dir.display().to_string(),
            Tone::Plain,
        );
        ui::print_status_line(
            "Files written",
            &format!(
                "{} file(s), {}",
                report.files.len(),
                ui::bytes_human(report.total_bytes)
            ),
            Tone::Plain,
        );

        let backup_text = if report.updated_existing {
            format!(
                "original backup kept ({} file(s)) in {}",
                report.backup_total,
                report.backup_dir.display()
            )
        } else {
            format!(
                "{} old file(s) moved to {} ({} file(s) in backup now)",
                report.backed_up_now,
                report.backup_dir.display(),
                report.backup_total
            )
        };
        ui::print_status_line("Backup", &backup_text, Tone::Plain);
        if report.used_fallback_manifest {
            ui::print_status_line(
                "Source listing",
                "GitHub API listing failed; built-in fallback manifest was used",
                Tone::Warn,
            );
        }
        ui::print_status_line(
            "Service 'zapret'",
            outcome.short_label(),
            outcome_tone(outcome),
        );
        ui::print_status_line(
            "Log file",
            &self.logger.path().display().to_string(),
            Tone::Plain,
        );

        self.logger.info(format!(
            "Install summary: files={} bytes={} backed_up_now={} backup_total={} updated_existing={} fallback_manifest={} service={}",
            report.files.len(),
            report.total_bytes,
            report.backed_up_now,
            report.backup_total,
            report.updated_existing,
            report.used_fallback_manifest,
            outcome.short_label()
        ));
    }

    fn print_rollback_summary(&mut self, report: &RollbackReport, outcome: &ServiceOutcome) {
        let service_failed = outcome.is_failure();
        ui::section("REMOVE SERVICE SUMMARY");
        ui::print_status_line(
            "Result",
            if service_failed {
                "LISTS RESTORED, SERVICE REINSTALL FAILED"
            } else {
                "SUCCESS - lists restored from backup"
            },
            if service_failed { Tone::Error } else { Tone::Ok },
        );
        ui::print_status_line(
            "Target",
            &report.target_dir.display().to_string(),
            Tone::Plain,
        );
        ui::print_status_line(
            "Restored",
            &format!(
                "{} file(s) from {}",
                report.restored_files.len(),
                report.backup_dir.display()
            ),
            Tone::Plain,
        );
        ui::print_status_line(
            "Removed",
            &format!(
                "{} file(s) downloaded by HostFix",
                report.removed_files.len()
            ),
            Tone::Plain,
        );
        ui::print_status_line(
            "Backup folder",
            &format!(
                "cleaned ({} entr{})",
                report.cleaned_backup_entries,
                if report.cleaned_backup_entries == 1 {
                    "y"
                } else {
                    "ies"
                }
            ),
            Tone::Plain,
        );
        ui::print_status_line(
            "Service 'zapret'",
            outcome.short_label(),
            outcome_tone(outcome),
        );
        ui::print_status_line(
            "Log file",
            &self.logger.path().display().to_string(),
            Tone::Plain,
        );

        self.logger.info(format!(
            "Remove summary: target={} restored={} removed={} backup_cleaned={} service={}",
            report.target_dir.display(),
            report.restored_files.len(),
            report.removed_files.len(),
            report.cleaned_backup_entries,
            outcome.short_label()
        ));
    }

    fn finish(&mut self) {
        let path = self.logger.path().display().to_string();
        let errors = self.errors;
        self.logger
            .info(format!("Session finished (error count: {errors})."));
        self.logger.action(format!("LOG       {path}"));
        if errors > 0 {
            println!();
            println!(
                "  {} {} error(s) occurred during this session. See the log for details.",
                "Finished with".red().bold(),
                errors.to_string().red().bold()
            );
        }
        ui::print_log_location(self.logger.path());
    }
}

fn outcome_tone(outcome: &ServiceOutcome) -> Tone {
    match outcome {
        ServiceOutcome::Reinstalled => Tone::Ok,
        ServiceOutcome::SkippedNotInstalled | ServiceOutcome::Unsupported => Tone::Plain,
        ServiceOutcome::Failed(_) => Tone::Error,
    }
}

#[cfg(windows)]
fn open_in_browser(url: &str) -> Result<(), String> {
    let status = Command::new("cmd.exe")
        .args(["/C", "start", "", url])
        .status()
        .map_err(|e| format!("cmd.exe failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("browser launcher exited with {status}"))
    }
}

#[cfg(not(windows))]
fn open_in_browser(url: &str) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let status = Command::new(program)
        .arg(url)
        .status()
        .map_err(|e| format!("{program} failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}
