use std::io::{self, IsTerminal, Write};
use std::path::Path;

use colored::Colorize;

use crate::constants::{APP_NAME, APP_VERSION, ZAPRET_URL};

const BORDER_WIDTH: usize = 62;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Info,
    Ok,
    Warn,
    Error,
}

pub fn clear_screen_if_tty() {
    if io::stdout().is_terminal() {
        print!("\x1b[2J\x1b[H");
        let _ = io::stdout().flush();
    }
}

pub fn print_banner() {
    let logo = r#"  ██╗  ██╗ ██████╗ ███████╗████████╗███████╗██╗██╗  ██╗
  ██║  ██║██╔═══██╗██╔════╝╚══██╔══╝██╔════╝██║╚██╗██╔╝
  ███████║██║   ██║███████╗   ██║   █████╗  ██║ ╚███╔╝
  ██╔══██║██║   ██║╚════██║   ██║   ██╔══╝  ██║ ██╔██╗
  ██║  ██║╚██████╔╝███████║   ██║   ███████╗██║██╔╝ ██╗
  ╚═╝  ╚═╝ ╚═════╝ ╚══════╝   ╚═╝   ╚══════╝╚═╝╚═╝  ╚═╝"#;
    println!();
    println!("{}", logo.cyan().bold());
    println!(
        "  {}  {}",
        format!("{APP_NAME} v{APP_VERSION}").bold(),
        "· zapret domain-list manager".dimmed()
    );
    println!("  {}", ZAPRET_URL.dimmed());
}

pub fn section(title: &str) {
    let width = BORDER_WIDTH;
    println!();
    println!("{}", format!("  ┌{}┐", "─".repeat(width)).cyan());
    println!(
        "{}",
        format!("  │  {:<width$}│", title, width = width - 2)
            .cyan()
            .bold()
    );
    println!("{}", format!("  └{}┘", "─".repeat(width)).cyan());
}

/// Renders a numbered menu inside a box. Labels must be single-line ASCII to
/// keep the right border aligned.
pub fn menu_box(title: &str, items: &[(&str, &str)]) {
    let width = BORDER_WIDTH;
    section(title);
    println!("  {}", format!("┌{}┐", "─".repeat(width)).dimmed());

    for (key, label) in items {
        let key_text = format!("{key}.");
        let used = 2 + key_text.chars().count().max(2) + 2 + label.chars().count();
        let padding = width.saturating_sub(used);
        println!(
            "  {} {:<2}  {}{} {}",
            "│".dimmed(),
            key_text.cyan().bold(),
            label,
            " ".repeat(padding),
            "│".dimmed()
        );
    }

    println!("  {}", format!("└{}┘", "─".repeat(width)).dimmed());
}

/// Prompts for one line. Returns `None` on end of input (for example, when
/// input is piped and has run out).
pub fn prompt(label: &str) -> Option<String> {
    print!("  {} ", format!("{label}:").bold());
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) => {
            println!();
            None
        }
        Ok(_) => Some(line.trim().to_string()),
        Err(_) => None,
    }
}

pub fn pause_if_interactive() {
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        print!("  {}", "Press Enter to return to the menu...".dimmed());
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().read_line(&mut line);
    }
}

pub fn print_input_error(message: &str) {
    println!("  {} {}", "✖".red().bold(), message.red().bold());
}

pub fn print_info(message: &str) {
    println!("  {} {}", "•".cyan(), message);
}

pub fn print_status_line(label: &str, value: &str, tone: Tone) {
    let label_text = format!("{label:<16}");
    let value_text = match tone {
        Tone::Plain => value.normal().to_string(),
        Tone::Info => value.cyan().to_string(),
        Tone::Ok => value.green().bold().to_string(),
        Tone::Warn => value.yellow().bold().to_string(),
        Tone::Error => value.red().bold().to_string(),
    };
    println!(
        "  {} {} {}",
        label_text.dimmed(),
        "│".dimmed(),
        value_text
    );
}

/// Prints the path of the session log both to the console and keeps the
/// wording easy to spot in captured output.
pub fn print_log_location(path: &Path) {
    println!();
    println!(
        "  {} {}",
        "Log saved to:".bold(),
        path.display().to_string().cyan().underline()
    );
}

pub fn bytes_human(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
