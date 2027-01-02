use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::Local;
use colored::Colorize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Error,
    Step,
    Action,
}

impl Level {
    fn file_badge(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Ok => " OK ",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
            Level::Step => "STEP",
            Level::Action => "ACT ",
        }
    }
}

/// Session logger. Every line is written to the console and immediately
/// flushed to the session log file, so the log survives an unexpected exit.
pub struct Logger {
    path: PathBuf,
    file: File,
}

impl Logger {
    pub fn new(logs_dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(logs_dir)?;

        let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let (path, file) = open_unique_log(logs_dir, &stamp)?;

        let mut logger = Self { path, file };
        logger.write_raw(&format!(
            "{} v{} - session started ({})",
            crate::constants::APP_NAME,
            crate::constants::APP_VERSION,
            Local::now().format("%Y-%m-%d %H:%M:%S %z")
        ));
        Ok(logger)
    }

    fn write_raw(&mut self, line: &str) {
        let _ = writeln!(self.file, "{line}");
        let _ = self.file.flush();
    }

    pub fn log(&mut self, level: Level, message: &str) {
        let timestamp_file = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let timestamp_console = Local::now().format("%H:%M:%S").to_string();

        let lines: Vec<&str> = if message.is_empty() {
            vec![""]
        } else {
            message.lines().collect()
        };

        for line in lines {
            self.write_raw(&format!(
                "[{timestamp_file}] [{}] {line}",
                level.file_badge()
            ));

            let badge = format!("[{}]", level.file_badge());
            let console_line = match level {
                Level::Info => format!(
                    "{} {} {}",
                    timestamp_console.dimmed(),
                    badge.cyan(),
                    line
                ),
                Level::Ok => format!(
                    "{} {} {}",
                    timestamp_console.dimmed(),
                    badge.green().bold(),
                    line.green()
                ),
                Level::Warn => format!(
                    "{} {} {}",
                    timestamp_console.dimmed(),
                    badge.yellow().bold(),
                    line.yellow()
                ),
                Level::Error => format!(
                    "{} {} {}",
                    timestamp_console.dimmed(),
                    badge.red().bold(),
                    line.red().bold()
                ),
                Level::Step => format!(
                    "{} {} {}",
                    timestamp_console.dimmed(),
                    badge.blue().bold(),
                    line.bright_blue().bold()
                ),
                Level::Action => format!(
                    "{} {} {}",
                    timestamp_console.dimmed(),
                    badge.normal(),
                    line
                ),
            };
            println!("{console_line}");
        }
    }

    pub fn info(&mut self, message: impl AsRef<str>) {
        self.log(Level::Info, message.as_ref());
    }

    pub fn ok(&mut self, message: impl AsRef<str>) {
        self.log(Level::Ok, message.as_ref());
    }

    pub fn warn(&mut self, message: impl AsRef<str>) {
        self.log(Level::Warn, message.as_ref());
    }

    pub fn error(&mut self, message: impl AsRef<str>) {
        self.log(Level::Error, message.as_ref());
    }

    pub fn step(&mut self, message: impl AsRef<str>) {
        self.log(Level::Step, message.as_ref());
    }

    pub fn action(&mut self, message: impl AsRef<str>) {
        self.log(Level::Action, message.as_ref());
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn open_unique_log(logs_dir: &Path, stamp: &str) -> io::Result<(PathBuf, File)> {
    for attempt in 0..1000 {
        let name = if attempt == 0 {
            format!("{stamp}.txt")
        } else {
            format!("{stamp}-{attempt}.txt")
        };
        let path = logs_dir.join(name);
        match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a unique log file name",
    ))
}
