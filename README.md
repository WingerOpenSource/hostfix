<div align="center">

# HostFix

**A clean, colourful console manager for [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) domain lists.**

Install curated lists from this repository, keep the originals safe, roll everything back in one keystroke, and let HostFix restart your existing `zapret` Windows service for you.

[![Build](https://img.shields.io/github/actions/workflow/status/WingerOpenSource/hostfix/release.yml?branch=main&label=build)](https://github.com/WingerOpenSource/hostfix/actions/workflows/release.yml)
[![Release](https://img.shields.io/github/v/release/WingerOpenSource/hostfix?label=release)](https://github.com/WingerOpenSource/hostfix/releases)
[![Rust](https://img.shields.io/badge/rust-1.74%2B-orange)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

**English** | [Русский](README.ru.md)

</div>

---

## Table of contents

- [Why HostFix](#why-hostfix)
- [Features](#features)
- [Preview](#preview)
- [Requirements](#requirements)
- [Installation](#installation)
- [Usage](#usage)
  - [1. Install service](#1-install-service)
  - [2. Remove service](#2-remove-service)
  - [3. Settings](#3-settings)
  - [4. Open source code](#4-open-source-code)
  - [5. Exit](#5-exit)
- [Automatic service reinstallation](#automatic-service-reinstallation)
- [Logs, backup and state](#logs-backup-and-state)
- [How the files are downloaded](#how-the-files-are-downloaded)
- [Repository layout](#repository-layout)
- [Environment variables](#environment-variables)
- [Building from source](#building-from-source)
- [CI/CD and releases](#cicd-and-releases)
- [Troubleshooting](#troubleshooting)
- [Security notes](#security-notes)
- [License](#license)

---

## Why HostFix

Updating zapret lists by hand means finding every file, copying it to the right place, remembering what was there before, and then reinstalling the Windows service so the new lists are picked up. HostFix turns that into a short, logged, reversible operation:

- **One source of truth** — list files live in [`config/zapret/lists`](config/zapret/lists) of this repository.
- **Nothing is lost** — files that were in `lists` before installation are moved to `Documents\hostfix\backup`.
- **Nothing is hidden** — every download, backup, write, deletion and service step is written to a timestamped log file and shown on screen.
- **Nothing is left broken** — files are downloaded into memory first, and filesystem changes are rolled back if a write fails.
- **Service aware** — if the `zapret` Windows service is already installed, HostFix rebuilds it with the strategy and settings you already use.

## Features

| Menu item | What it does |
| --- | --- |
| **1. Install service** | Lets you pick a target (`zapret`), asks for the zapret root folder, downloads every file from `config/zapret/lists`, backs up the old `lists` contents and writes the new files. Then re-installs the existing Windows service, if any. |
| **2. Remove service** | Deletes the files HostFix wrote, restores the original files from `Documents\hostfix\backup`, cleans the backup and refreshes the Windows service if it is installed. |
| **3. Settings** | Changes the remembered zapret folder. The folder is validated before it is saved. |
| **4. Open source code** | Opens `https://github.com/WingerOpenSource/hostfix` in your default browser. |
| **5. Exit** | Closes HostFix and prints the exact path of the session log. |

Additional details:

- Coloured console UI with clear `INFO`, `OK`, `WARN`, `ERROR` and action lines. **Errors are always highlighted in red.**
- Session log files are named `YYYY-MM-DD_HH-MM-SS.txt` and saved to `Documents\hostfix\logs\`.
- Repeated installation into the same zapret folder updates the lists while keeping the **original** backup intact.
- Installing into a different folder automatically rolls back the previous HostFix installation first.
- Existing Flowseal settings are respected when rebuilding the service: `Game Filter` (`utils\game_filter.enabled`), `YouTube WS` (`utils\youtube_ws.enabled`) and both `winws2.exe` and the older `winws.exe` strategies.
- No installer, no runtime, no telemetry — a single `hostfix.exe`.

## Preview

```text
  ██╗  ██╗ ██████╗ ███████╗████████╗███████╗██╗██╗  ██╗
  ██║  ██║██╔═══██╗██╔════╝╚══██╔══╝██╔════╝██║╚██╗██╔╝
  ███████║██║   ██║███████╗   ██║   █████╗  ██║ ╚███╔╝
  ██╔══██║██║   ██║╚════██║   ██║   ██╔══╝  ██║ ██╔██╗
  ██║  ██║╚██████╔╝███████║   ██║   ███████╗██║██╔╝ ██╗
  ╚═╝  ╚═╝ ╚═════╝ ╚══════╝   ╚═╝   ╚══════╝╚═╝╚═╝  ╚═╝
  HostFix v1.0.0 · zapret domain-list manager

  Zapret folder   │ C:\zapret
  HostFix lists   │ installed in C:\zapret

  ┌──────────────────────────────────────────────────────────────┐
  │  MAIN MENU                                                   │
  └──────────────────────────────────────────────────────────────┘
  ┌──────────────────────────────────────────────────────────────┐
  │  1.  Install service                                         │
  │  2.  Remove service                                          │
  │  3.  Settings                                                │
  │  4.  Open source code                                        │
  │  5.  Exit                                                    │
  └──────────────────────────────────────────────────────────────┘

  Select an option [1-5]: 1
```

```text
  ┌──────────────────────────────────────────────────────────────┐
  │  INSTALLATION SUMMARY                                        │
  └──────────────────────────────────────────────────────────────┘
  Result           │ SUCCESS - lists installed
  Target           │ C:\zapret
  Files written    │ 9 file(s), 581.6 KB
  Backup           │ 9 old file(s) moved to C:\Users\you\Documents\hostfix\backup (9 file(s) in backup now)
  Service 'zapret' │ REINSTALLED
  Log file         │ C:\Users\you\Documents\hostfix\logs\2026-01-02_14-35-08.txt

  Log saved to: C:\Users\you\Documents\hostfix\logs\2026-01-02_14-35-08.txt
```

> Exact log lines and summary values depend on your files and system. Errors are printed in red.

## Requirements

- **Windows 10 or Windows 11 (x64)**. HostFix is a Windows console application.
- A local installation of **[Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)**. Version 2.0.x with `winws2.exe` is recommended; older `winws.exe` strategies are also parsed.
- Internet access to `api.github.com` and `raw.githubusercontent.com` for downloads.
- **Administrator rights** are optional for lists, but required for the automatic `zapret` service reinstall. Run HostFix from an elevated terminal (*Run as administrator*) if the `zapret` service is installed.

HostFix does not bundle zapret. Follow the zapret project's own instructions to install it and, if needed, install its Windows service via `service.bat` first.

## Installation

1. Open the [Releases](https://github.com/WingerOpenSource/hostfix/releases) page.
2. Download **`hostfix-v1.0.0-windows-x86_64.zip`** (recommended) or the standalone **`hostfix.exe`**.
3. Verify the download with `SHA256SUMS.txt` if you want:

   ```powershell
   Get-FileHash .\hostfix-v1.0.0-windows-x86_64.zip -Algorithm SHA256
   Get-Content .\SHA256SUMS.txt
   ```

4. Extract the archive and run `hostfix.exe` from Windows Terminal, PowerShell or `cmd`.
   The build is not code-signed, so Windows SmartScreen may ask for confirmation the first time.

---

## Usage

Run `hostfix.exe`. The main menu is shown every time:

```text
1. Install service
2. Remove service
3. Settings
4. Open source code
5. Exit
```

Type a number and press **Enter**. All paths can be typed with or without surrounding quotes; `%USERPROFILE%`-style environment variables are expanded. Enter `0` where offered to go back/cancel.

### 1. Install service

1. Choose **Install service**.
2. Choose **zapret** (the only supported target for now).
3. Enter the **root folder of zapret** — the folder that contains `lists`, `bin`, `service.bat`, `general.bat`, etc.
   - On first use HostFix asks for the path.
   - On later runs the saved folder is shown as the default; press **Enter** to keep it.
   - The folder must exist and look like a zapret installation (`lists`, `bin`, `winws2.exe`, `winws.exe`, `service.bat` or `general.bat` must be present).
4. HostFix performs the following steps, logging each one:

   | Step | What happens | Log marker |
   | --- | --- | --- |
   | Resolve source | Downloads the file list from `config/zapret/lists` through the GitHub Contents API. If the API is unavailable, a built-in fallback manifest is used and a warning is shown. | `LIST` / `WARN` |
   | Download | Every file is downloaded from `raw.githubusercontent.com` into memory. Nothing on disk is touched yet. | `DOWNLOAD` |
   | Prepare backup | Ensures `Documents\hostfix\backup` is ready. Leftover backup data without an installation state is preserved in a sibling `backup-leftover-<date>-<time>` folder. | `BACKUP` |
   | Back up old lists | **Every existing file** in `<zapret>\lists` (recursively) is moved to `Documents\hostfix\backup`, keeping relative paths. | `BACKUP` |
   | Write new lists | All downloaded files are written to `<zapret>\lists`, replacing the folder's contents. | `WRITE` |
   | Save state | `Documents\hostfix\state.json` is written atomically. | `STATE` |
   | Service refresh | If the Windows service `zapret` exists, it is stopped, removed, re-created with the installed strategy and started again. | `SERVICE` |

5. A summary is printed with the result, number of files, backup path, service result and log file path. If anything failed, the error is red and the operation is marked as failed.

Notes:

- **Failed downloads change nothing.** All files must download successfully before the lists folder is modified.
- **Failed writes are undone.** Files that were written are removed and backed-up files are moved back.
- **Re-installing into the same folder** updates the installed lists, removes files that are no longer in the repository, and keeps the original backup untouched.
- **Installing into a different folder** rolls back the previous HostFix installation first, then installs into the new folder.
- If `<zapret>\lists` did not exist, HostFix creates it and removes it again during rollback if it is empty.
- The folder path is saved to settings after it has been validated.

### 2. Remove service

This menu item rolls back the HostFix list installation. **It does not uninstall the Windows `zapret` service itself** — the name matches the menu requested for the utility; the service is refreshed, not removed.

1. Choose **Remove service**.
2. HostFix:
   - copies every file from `Documents\hostfix\backup` back to `<zapret>\lists` (overwriting the installed copies and recreating subfolders if needed);
   - deletes every file that HostFix wrote and that had no original counterpart in the backup;
   - removes `state.json`;
   - cleans the backup folder — the backup is kept intact until every restore has succeeded, so a failed restore can simply be retried;
   - re-installs the existing Windows service `zapret` if it is installed, so it restarts with the restored lists.
3. Files that you added to `lists` yourself after installation and that are not tracked in `state.json` are left alone.

If HostFix is not installed, the action is harmless and reports `NOTHING TO REMOVE`. Restored files keep their names and contents; empty folders that HostFix created (`lists`) are removed when empty.

### 3. Settings

Shows the saved zapret folder and lets you change it. The new folder is validated in the same way as during installation and saved to `Documents\hostfix\config.json`.

- Press **Enter** to keep the current value.
- Enter **0** to return without changes.
- Changing the folder does not move an existing installation. If an active installation targets another folder, HostFix warns you: **Remove service** will still restore the folder recorded in `state.json`. Run **Remove service** first if you want to switch.

### 4. Open source code

Opens [`https://github.com/WingerOpenSource/hostfix`](https://github.com/WingerOpenSource/hostfix) in the default browser and logs the action.

### 5. Exit

Closes HostFix. The session is finalized in the log and the full log path is printed:

```text
  Log saved to: C:\Users\you\Documents\hostfix\logs\2026-01-02_14-35-08.txt
```

**Exit codes:** `0` when the session finished without operation errors, `1` if any operation (download, install, rollback, browser launch, service reinstall) failed. Invalid menu input does not count as an operation error.

---

## Automatic service reinstallation

After a successful install or rollback, HostFix calls `service::reinstall_if_installed`. The step is deliberately best-effort: the lists are already in place, and a service problem never rolls them back.

What HostFix does:

1. Checks whether the Windows service `zapret` exists (`sc.exe query zapret`). If it does not exist, the step is skipped with an informational log line.
2. Checks for administrator rights (high integrity token). Without elevation it logs a red error explaining that lists were updated but the service was not restarted.
3. Reads the current strategy file name from the service registry value  
   `HKLM\SYSTEM\CurrentControlSet\Services\zapret` → `zapret-discord-youtube`.
4. Reads that `.bat` file from the zapret folder and extracts the complete `start ... winws2.exe` / `winws.exe` command, including `^` line continuations.
5. Expands the Flowseal placeholders exactly as `service.bat` does:
   - `%BIN%`, `%LISTS%`, `%LUA%`, `%~dp0`
   - `%GameFilter%`, `%GameFilterTCP%`, `%GameFilterUDP%` from `utils\game_filter.enabled`
   - `%YoutubeWSOptions%`, `%YoutubeWSProfile%` from `utils\youtube_ws.enabled` (`disabled`, `ws-fake`, `ws-disorder`, `ws-disorder2`; a missing file defaults to `ws-disorder` like in Flowseal)
   - unknown `%VARIABLE%` placeholders are left as-is with a yellow warning
6. Stops and deletes the old service registration, waits until the service object is gone, then registers it again with `sc.exe create` using `"<zapret>\bin\winws2.exe" --chdir <expanded arguments>`, display name `zapret`, automatic startup, and starts it.
7. Writes the strategy name back to the service registry key.
8. Logs every step. If parsing fails, the old service is **not** stopped or deleted.

This mirrors the Flowseal 2.0.x `service.bat` strategy installation. If you later change strategy or options in Flowseal, run `service.bat` once to update the registry, and HostFix will pick up the new strategy on the next install.

> The `zapret` service itself must already exist. HostFix never creates a service from scratch and never installs zapret.

## Logs, backup and state

Everything HostFix stores lives under the user's real **Documents** folder (resolved through the Windows Known Folder API, so OneDrive-redirected Documents folders work):

```text
%USERPROFILE%\Documents\hostfix\
├─ logs\
│  └─ 2026-01-02_14-35-08.txt     session log (date-time.txt)
├─ backup\                        files moved out of <zapret>\lists
│  ├─ list-general.txt
│  └─ ...
├─ config.json                    saved zapret folder
├─ state.json                     active installation (target, files written, ...)
└─ backup-leftover-YYYYMMDD-HHMMSS\   only if stale backup data was found
```

- **Logs** — one plain-text file per run, named after local date and time (`YYYY-MM-DD_HH-MM-SS.txt`; a numeric suffix is added if two sessions start in the same second). Lines are flushed immediately. The file contains the full timestamped history; the console shows the same messages with colours. The path is printed after each action and again on exit.
- **Backup** — contains the original files exactly as they were before the first installation, with relative paths preserved. The backup folder is emptied only after a successful rollback.
- **State** — `state.json` records the target folder, lists folder, installation time, the file names HostFix wrote, and whether HostFix created the `lists` folder. It is written atomically via a temporary file and rename.
- **Config** — `config.json` stores the last validated zapret folder. If it is corrupted, HostFix logs a warning and continues with defaults.

## How the files are downloaded

The source of truth is this repository:

```text
https://github.com/WingerOpenSource/hostfix/tree/main/config/zapret/lists
```

- The file list is obtained from the GitHub Contents API:
  `GET https://api.github.com/repos/WingerOpenSource/hostfix/contents/config/zapret/lists?ref=main`
- File contents are downloaded from raw GitHub:
  `https://raw.githubusercontent.com/WingerOpenSource/hostfix/main/config/zapret/lists/<file>`
- Only regular files are installed. Sub-folders in the listing are ignored; every file name is validated to be a plain name (no slashes, drive letters, control characters or `..`), and names that collide case-insensitively are rejected.
- Each file is limited to 64 MB, listed API responses to 4 MB.
- If the Contents API fails (for example, the unauthenticated 60 requests/hour limit), HostFix logs a yellow warning and falls back to the built-in manifest in [`src/constants.rs`](src/constants.rs), while still downloading from the repository. If a raw download fails, the installation is aborted before any local change.
- HTTPS uses the Windows native TLS stack (SChannel) with the system certificate store. Set `GITHUB_TOKEN` or `GH_TOKEN` to raise the GitHub API rate limit.

### Updating lists

Edit or add files under [`config/zapret/lists`](config/zapret/lists), commit and push. Existing installations pick up the new files on the next **Install service**, because the folder is listed dynamically — no rebuild is required. If you add new files and want the API-failure fallback to include them too, add their names to `FALLBACK_LIST_FILES` in `src/constants.rs`.

## Repository layout

```text
hostfix/
├─ .github/workflows/release.yml   CI: tests, build, package, GitHub Release
├─ config/zapret/lists/            list files served to HostFix clients
├─ src/
│  ├─ main.rs                      entry point, startup and fatal errors
│  ├─ app.rs                       menu actions and summaries
│  ├─ ui.rs                        banner, boxes, prompts, colours
│  ├─ logger.rs                    console + file logger
│  ├─ paths.rs                     Documents resolution, path validation, atomic writes
│  ├─ config.rs                    config.json and state.json
│  ├─ remote.rs                    GitHub Contents API + raw downloads
│  ├─ installer.rs                 install/update/rollback, backup and transactions
│  └─ service.rs                   strategy parser and Windows service reinstall
├─ Cargo.toml / Cargo.lock         Rust package, version 1.0.0
├─ README.md                       English documentation (primary)
├─ README.ru.md                    Russian documentation
└─ LICENSE                         MIT
```

## Environment variables

All are optional; normal users do not need to set any of them.

| Variable | Default | Purpose |
| --- | --- | --- |
| `HOSTFIX_DATA_DIR` | `Documents\hostfix` | Overrides the data folder (logs, backup, config, state). Useful for testing or portable setups. |
| `HOSTFIX_REPO` | `WingerOpenSource/hostfix` | `owner/repo` to download lists from, e.g. a fork. |
| `HOSTFIX_BRANCH` | `main` | Branch used for the Contents API and raw downloads. |
| `HOSTFIX_API_BASE` | `https://api.github.com` | Base URL for the Contents API. |
| `HOSTFIX_RAW_BASE` | `https://raw.githubusercontent.com` | Base URL for raw downloads. |
| `GITHUB_TOKEN` / `GH_TOKEN` | unset | Optional bearer token for GitHub API requests (raises rate limits). Only sent to `HOSTFIX_API_BASE`. |

> The **Open source code** menu item always opens the upstream repository URL, even if downloads are redirected with environment variables.

## Building from source

Prerequisites: Windows with Rust stable (1.74+) and the MSVC C++ build tools (linker) installed, for example via [rustup](https://rustup.rs/) with the default `stable-x86_64-pc-windows-msvc` toolchain.

```powershell
git clone https://github.com/WingerOpenSource/hostfix.git
cd hostfix
cargo test --locked --all-targets
cargo build --release --locked
.\target\release\hostfix.exe
```

The build uses only the Windows native TLS stack (`native-tls` / SChannel), so no OpenSSL or C compiler is required on Windows beyond the normal Rust MSVC linker.

## CI/CD and releases

The workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) runs on every push to `main`, on tags matching `v*`, and on manual dispatch:

1. **Test** — `cargo test --locked --all-targets` (unit tests for strategy parsing, paths, config, and install/update/rollback transactions against a local mock HTTP server).
2. **Build** — `cargo build --release --locked` on `windows-latest`.
3. **Package** — produces:
   - `hostfix-v1.0.0-windows-x86_64.zip` (executable, both READMEs, license);
   - standalone `hostfix.exe`;
   - `SHA256SUMS.txt`.
4. **Release** — on a `v*` tag (or manual run with **publish_release** enabled), the files are attached to a GitHub Release named `HostFix v1.0.0`.

The version comes from `Cargo.toml` (**1.0.0**). The workflow verifies that a pushed tag matches the package version, so the release tag is `v1.0.0`.

To publish a release:

```powershell
git tag v1.0.0
git push origin main --tags
```

Or open **Actions → Build and Release → Run workflow** on `main` with `publish_release` checked; the workflow creates the `v1.0.0` tag/release at that commit. Build artifacts are always uploaded to the workflow run as well.

## Troubleshooting

| Problem | What to do |
| --- | --- |
| *This folder does not look like a zapret folder* | Point HostFix at the root folder of Flowseal/zapret-discord-youtube (the one containing `lists`, `bin` and `service.bat`), not at `bin` or `lists` itself. |
| *Administrator privileges are required to reinstall the 'zapret' service* | Lists were already installed or restored. Reopen Windows Terminal as Administrator, run HostFix again and repeat the action to refresh the service. Alternatively restart the service manually from `services.msc` or `service.bat`. |
| *Could not determine the strategy used by the 'zapret' service* | Run `service.bat` in zapret and reinstall/choose the strategy once, then try HostFix again. |
| *The installed strategy '...' was not found* | The registry points to a `.bat` that no longer exists in the zapret folder. Reinstall the service with `service.bat`. |
| *The old 'zapret' service did not stop within 15 seconds* | The service is still marked for deletion. Stop it manually (`sc stop zapret` in an elevated terminal), restart Windows if needed, and run the action again. |
| Yellow warning about the GitHub API / fallback manifest | The unauthenticated API limit or network filtering blocked the directory listing. Raw downloads may still work; set `GITHUB_TOKEN` to avoid the limit. |
| Download fails, nothing changed | Check the connection and that the repository/branch (`HOSTFIX_REPO`, `HOSTFIX_BRANCH`) contains `config/zapret/lists`. Because everything is downloaded first, the zapret folder is untouched. |
| Backup is not empty after *Remove service* | A restore or cleanup step failed; the log contains the exact path. Fix the lock/permission issue and run **Remove service** again — the backup is kept until restoring succeeds. |
| A leftover `backup-leftover-*` folder appeared | HostFix found backup files without `state.json` (for example after an interrupted run). They were preserved instead of being overwritten; inspect them and delete manually if not needed. |
| Colours look wrong | Use Windows Terminal or a modern console host; HostFix enables virtual-terminal processing automatically and `colored` falls back to plain text when colours are unavailable. |

## Security notes

- HostFix does **not** collect telemetry or send data anywhere except the GitHub URLs described above.
- Downloaded files come only from the configured repository over HTTPS. Remote file names are restricted to plain names, so the repository listing cannot write outside `<zapret>\lists`.
- HostFix only deletes files listed in its own `state.json` (or backup copies while cleaning the backup folder after rollback). User files added later are not tracked or removed.
- `state.json` is validated before rollback; unsafe file names in a tampered state file are rejected.
- Release binaries are unsigned; verify `SHA256SUMS.txt` and review the source if you need assurance.

## License

[MIT](LICENSE) © 2026 WingerOpenSource
