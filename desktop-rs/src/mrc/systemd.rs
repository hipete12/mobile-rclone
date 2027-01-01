//! Starts the service with the system.

use crate::vault_seed::DesktopPaths;
use std::path::{Path, PathBuf};
use std::process::Command;

const UNIT: &str = "mrc.service";

/// The service of this user, or of the whole system for root.
pub struct Unit {
    is_root: bool,
    file: PathBuf,
}

/// For use between quotes in a unit file.
fn quoted(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$");
    format!("\"{escaped}\"")
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    // After "su" nothing tells where the services of the user are.
    let usual = format!("/run/user/{}", unsafe { libc::geteuid() });
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() && Path::new(&usual).exists() {
        command.env("XDG_RUNTIME_DIR", usual);
    }
    let out = command.output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if error.is_empty() { format!("{program} {} has failed", args.join(" ")) } else { error })
}

fn stays_after_logout() -> bool {
    let user = std::env::var("USER").or_else(|_| {
        let out = Command::new("id").arg("-un").output()?;
        Ok::<_, std::io::Error>(String::from_utf8_lossy(&out.stdout).trim().to_string())
    });
    user.is_ok_and(|user| !user.is_empty() && Path::new("/var/lib/systemd/linger").join(user).exists())
}

impl Unit {
    pub fn new() -> Self {
        let is_root = unsafe { libc::geteuid() } == 0;
        let dir = if is_root {
            PathBuf::from("/etc/systemd/system")
        } else {
            let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
            let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config");
            config.unwrap_or_else(home).join("systemd/user")
        };
        Self { is_root, file: dir.join(UNIT) }
    }

    pub fn is_installed(&self) -> bool {
        self.file.exists()
    }

    fn systemctl(&self, args: &[&str]) -> Result<(), String> {
        if self.is_root {
            return run("systemctl", args);
        }
        run("systemctl", &[&["--user"], args].concat())
    }

    fn content(&self, program: &Path, paths: &[String]) -> String {
        let args: String = paths.iter().map(|a| format!(" {}", quoted(a))).collect();
        let program = quoted(&program.to_string_lossy());
        let home = match std::env::var("HOME") {
            Ok(home) if self.is_root => format!("Environment={}\n", quoted(&format!("HOME={home}"))),
            _ => String::new(),
        };
        let target = if self.is_root { "multi-user.target" } else { "default.target" };
        format!(
            "[Unit]\n\
             Description=mobile-rclone in the background (mrc)\n\n\
             [Service]\n\
             ExecStart={program}{args} run\n\
             {home}\
             Restart=on-failure\n\
             RestartSec=30\n\
             IOSchedulingClass=idle\n\n\
             [Install]\n\
             WantedBy={target}\n"
        )
    }

    /// `paths` are the options that lead to other folders than the usual ones.
    pub fn install(&self, paths: &[String]) -> Result<Vec<String>, String> {
        let by_sudo = std::env::var("SUDO_USER").ok().filter(|user| self.is_root && user != "root");
        if let Some(user) = by_sudo {
            return Err(format!(
                "Run this without sudo. With sudo the service would belong to root and not see the remotes of {user}"
            ));
        }
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        if !Path::new("/run/systemd/system").exists() {
            return Err("This system doesn't use systemd. Have it run \"mrc start\" when it starts".to_string());
        }
        let was_there = self.is_installed();
        let dir = self.file.parent().unwrap_or(Path::new("/"));
        std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&self.file, self.content(&program, paths)))
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        let started = self
            .systemctl(&["daemon-reload"])
            .and_then(|()| self.systemctl(&["enable", UNIT]))
            .and_then(|()| self.systemctl(&["restart", UNIT]));
        if let Err(e) = started {
            if !was_there {
                let _ = std::fs::remove_file(&self.file);
            }
            let hint = if e.contains("connect to bus") {
                ". Log in as this user directly or with ssh, not with su or sudo"
            } else {
                ""
            };
            return Err(format!("The service can't be installed: {e}{hint}"));
        }
        let mut notes = Vec::new();
        // Otherwise a service of a user ends with the last login.
        if !self.is_root && !stays_after_logout() && run("loginctl", &["enable-linger"]).is_err() {
            notes.push("The service ends when you log out. To keep it running, run this once:".to_string());
            notes.push("  sudo loginctl enable-linger \"$USER\"".to_string());
        }
        Ok(notes)
    }

    pub fn uninstall(&self) -> Result<(), String> {
        self.systemctl(&["disable", "--now", UNIT])?;
        std::fs::remove_file(&self.file).map_err(|e| format!("{}: {e}", self.file.display()))?;
        self.systemctl(&["daemon-reload"])
    }

    pub fn start(&self) -> Result<(), String> {
        self.systemctl(&["start", UNIT])
    }
}

/// Starts the service without systemd. It goes on when the terminal is closed.
pub fn start_detached(paths: &DesktopPaths, options: &[String]) -> Result<std::process::Child, String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let errors = std::fs::File::create(paths.service_dir().join("start.log")).map_err(|e| e.to_string())?;
    let mut command = Command::new(program);
    command.args(options).args(["run", "--quiet"]).current_dir("/");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(errors);
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.spawn().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_files_keep_unusual_paths() {
        let unit = Unit { is_root: false, file: PathBuf::new() };
        let paths = ["--data-dir".to_string(), "/srv/my \"100%\" $data".to_string()];
        let content = unit.content(Path::new("/opt/my tools/mrc"), &paths);
        let line = r#"ExecStart="/opt/my tools/mrc" "--data-dir" "/srv/my \"100%%\" $$data" run"#;
        assert!(content.lines().any(|l| l == line), "{content}");
        assert!(content.contains("WantedBy=default.target"));
        assert!(Unit { is_root: true, ..unit }.content(Path::new("/mrc"), &[]).contains("WantedBy=multi-user.target"));
    }
}
