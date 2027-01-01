use super::encoded;
use super::webdav::WebDav;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// A computer with its own vault and settings.
pub struct Computer {
    pub dir: TempDir,
}

impl Computer {
    pub fn new() -> Self {
        Self { dir: TempDir::new().unwrap() }
    }

    pub fn with_remote(name: &str, cloud: &WebDav) -> Self {
        let computer = Self::new();
        let conf = computer.dir.path().join("rclone.conf");
        std::fs::write(&conf, cloud.conf(name)).unwrap();
        computer.ok(&["import", conf.to_str().unwrap()]);
        computer
    }

    pub fn run(&self, args: &[&str]) -> (bool, String) {
        self.run_with(args, None)
    }

    pub fn run_with(&self, args: &[&str], passphrase: Option<&str>) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mrc"));
        command.arg("--data-dir").arg(self.dir.path()).args(args);
        command.env("HOME", self.dir.path()).env("TZ", "UTC");
        command.stdin(std::process::Stdio::null()).env_remove("MRC_PASSPHRASE");
        if let Some(passphrase) = passphrase {
            command.env("MRC_PASSPHRASE", passphrase);
        }
        let out = command.output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args);
        assert!(ok, "mrc {args:?}: {text}\n{}", self.log());
        text
    }

    pub fn fails(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args);
        assert!(!ok, "mrc {args:?}: {text}");
        text
    }

    pub fn paths(&self) -> DesktopPaths {
        DesktopPaths::resolve(Some(self.dir.path()), None)
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.paths().service_dir().join("mrc.log")).unwrap_or_default()
    }

    pub fn wait_for(&self, what: &str, is_true: impl Fn() -> bool) {
        let begin = Instant::now();
        while !is_true() {
            assert!(begin.elapsed() < Duration::from_secs(30), "{what}\n{}", self.log());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        if self.paths().is_service_running() {
            let _ = self.run(&["stop"]);
        }
    }
}

pub fn put(cloud: &WebDav, path: &str, seed: u32) -> PathBuf {
    let file = cloud.root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, encoded(seed, 96, "x.png")).unwrap();
    file
}
