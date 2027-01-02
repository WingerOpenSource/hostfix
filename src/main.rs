mod app;
mod config;
mod constants;
mod installer;
mod logger;
mod paths;
mod remote;
mod service;
mod ui;

use std::process::ExitCode;

use colored::Colorize;

use app::App;
use config::AppConfig;
use logger::Logger;
use paths::AppPaths;
use remote::Repository;

fn main() -> ExitCode {
    // Enable ANSI colors in classic conhost console windows as well as in
    // Windows Terminal. Errors are ignored on terminals without VT support;
    // colored falls back gracefully.
    let _ = colored::control::set_virtual_terminal(true);

    match bootstrap() {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("{} {}", "HostFix fatal error:".red().bold(), err.red().bold());
            ExitCode::from(1)
        }
    }
}

fn bootstrap() -> Result<u8, String> {
    let paths = AppPaths::discover()?;
    paths.ensure_base_dirs()?;

    let mut logger = Logger::new(&paths.logs_dir)
        .map_err(|e| format!("Cannot create a log file in '{}': {e}", paths.logs_dir.display()))?;

    let config = match AppConfig::load(&paths.config_file) {
        Ok(config) => config,
        Err(err) => {
            logger.warn(err);
            logger.warn("Default settings will be used for this session.");
            AppConfig::default()
        }
    };

    let repo = Repository::from_env();
    let mut app = App::new(paths, logger, config, repo);
    let code = app.run();
    Ok(if code == 0 { 0 } else { 1 })
}
