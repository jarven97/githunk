//! Cross-platform shell profile discovery and safe Windows child-process CSV parsing.

use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellProfile {
    pub id: String,
    pub label: String,
    pub program: String,
    pub args: Vec<String>,
}

/// Discovers installed shell profiles available on the current host OS.
pub fn discover_shell_profiles() -> Vec<ShellProfile> {
    let mut profiles = Vec::new();
    let mut seen_programs = std::collections::HashSet::<String>::new();

    let mut push_if_new = |id: &str, label: &str, program: String, args: Vec<String>| {
        let key = program.to_ascii_lowercase();
        if seen_programs.insert(key) {
            profiles.push(ShellProfile {
                id: id.to_owned(),
                label: label.to_owned(),
                program,
                args,
            });
        }
    };

    #[cfg(target_os = "windows")]
    {
        let candidates: &[(&str, &str, &str, &[&str])] = &[
            ("pwsh", "PowerShell 7", "pwsh.exe", &["-NoLogo"]),
            (
                "powershell",
                "Windows PowerShell",
                "powershell.exe",
                &["-NoLogo"],
            ),
            (
                "git-bash",
                "Git Bash",
                r"C:\Program Files\Git\bin\bash.exe",
                &["--login", "-i"],
            ),
            ("wsl", "WSL", "wsl.exe", &[]),
            ("cmd", "Command Prompt", "cmd.exe", &[]),
        ];
        for &(id, label, program, args) in candidates {
            let exists = if program.contains('\\') {
                Path::new(program).exists()
            } else {
                which_in_path(program)
            };
            if exists {
                push_if_new(
                    id,
                    label,
                    program.to_owned(),
                    args.iter().map(|a| (*a).to_owned()).collect(),
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(env_shell) = std::env::var("SHELL")
            && !env_shell.trim().is_empty()
            && Path::new(&env_shell).exists()
        {
            let name = Path::new(&env_shell)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "shell".to_owned());
            push_if_new(&name, &name, env_shell, vec!["-l".to_owned()]);
        }

        let candidates: &[(&str, &str, &str, &[&str])] = &[
            ("zsh", "Zsh", "/bin/zsh", &["-l"]),
            ("fish", "Fish", "/opt/homebrew/bin/fish", &["-l"]),
            ("fish", "Fish", "/usr/local/bin/fish", &["-l"]),
            ("fish", "Fish", "/usr/bin/fish", &["-l"]),
            ("bash", "Bash", "/bin/bash", &["-l"]),
            ("bash", "Bash", "/usr/bin/bash", &["-l"]),
            ("sh", "POSIX sh", "/bin/sh", &[]),
        ];
        for &(id, label, program, args) in candidates {
            if Path::new(program).exists() {
                push_if_new(
                    id,
                    label,
                    program.to_owned(),
                    args.iter().map(|a| (*a).to_owned()).collect(),
                );
            }
        }
    }

    profiles
}

#[cfg(target_os = "windows")]
fn which_in_path(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(binary).is_file())
}

/// Parses CSV output from Windows `Get-CimInstance Win32_Process | Select-Object ParentProcessId,Name | ConvertTo-Csv -NoTypeInformation`.
///
/// Filters to active child processes whose `ParentProcessId` is in `parent_pids`,
/// skips Windows console host helpers (`conhost.exe`, `OpenConsole.exe`), and
/// deduplicates command names in discovery order.
pub fn parse_windows_cim_process_csv(csv: &str, parent_pids: &[u32]) -> Vec<String> {
    if parent_pids.is_empty() {
        return Vec::new();
    }
    let mut commands = Vec::new();
    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, ',');
        let Some(ppid_raw) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let ppid_clean = ppid_raw.trim().trim_matches('"');
        let Ok(ppid) = ppid_clean.parse::<u32>() else {
            continue;
        };
        if !parent_pids.contains(&ppid) {
            continue;
        }
        let name = name_raw.trim().trim_matches('"').trim();
        if name.is_empty()
            || name.eq_ignore_ascii_case("conhost.exe")
            || name.eq_ignore_ascii_case("openconsole.exe")
        {
            continue;
        }
        if !commands
            .iter()
            .any(|c: &String| c.eq_ignore_ascii_case(name))
        {
            commands.push(name.to_owned());
        }
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_cim_process_csv_and_filters_console_hosts() {
        let csv = "\
\"ParentProcessId\",\"Name\"
\"100\",\"conhost.exe\"
\"100\",\"OpenConsole.exe\"
\"100\",\"cargo.exe\"
\"200\",\"node.exe\"
\"100\",\"cargo.exe\"
\"100\",\"rustc.exe\"
";
        let found = parse_windows_cim_process_csv(csv, &[100]);
        assert_eq!(found, vec!["cargo.exe".to_owned(), "rustc.exe".to_owned()]);
        assert!(parse_windows_cim_process_csv(csv, &[]).is_empty());
    }

    #[test]
    fn discovers_at_least_one_shell_profile_on_host() {
        let profiles = discover_shell_profiles();
        assert!(!profiles.is_empty());
    }
}
