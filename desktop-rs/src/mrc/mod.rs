//! `mrc`: the app for the terminal, with a service that works in the background.

mod files;
pub mod service;
pub mod settings;
mod systemd;

use crate::backend::{FfiRcloneBackend, RcloneBackend};
use crate::cache_scheduler::PriorityMediaCacheScheduler;
use crate::duplicates::list_found;
use crate::media_cache::{is_missing_error, now_millis, FolderMediaCacheManager, RustMediaCompressor};
use crate::models::{CacheLocation, DesktopSettings, MediaCacheConfig, RemoteInfo, LOCAL_REMOTE};
use crate::vault_seed::DesktopPaths;
use clap::{ArgMatches, Args, FromArgMatches, Parser, Subcommand};
use service::{show_place, show_time, Mode, Request, Status};
use settings::Setting;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

pub type Place = CacheLocation;

#[derive(Parser)]
#[command(
    name = "mrc",
    version,
    about = "mobile-rclone for the terminal: small copies of pictures and videos, duplicates and files",
    after_help = "To begin:\n  mrc import backup.pqrclone      bring over the remotes from the app (Remotes > Backup)\n  mrc cache add drive:Photos      choose what is cached\n  mrc install                     work in the background, also after a restart"
)]
struct Cli {
    /// Keep the vault and the settings in this folder
    #[arg(long, global = true, value_name = "FOLDER")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the background service
    Start,
    /// Stop the background service
    Stop,
    /// Show what the background service is doing
    Status,
    /// Have all background jobs wait, here and in the app
    Suspend,
    /// Go on with the background jobs
    Resume,
    /// Show what the background service has done
    Logs {
        /// Go on showing new lines
        #[arg(short, long)]
        follow: bool,
        /// How many lines
        #[arg(short = 'n', long, default_value_t = 40)]
        lines: usize,
    },
    /// Have the system start the service, also after a restart
    Install,
    /// Don't have the system start the service any more
    Uninstall,
    /// Small copies of pictures and videos
    #[command(subcommand)]
    Cache(CacheCommand),
    /// Folders with the same pictures. Nothing is ever deleted here
    #[command(subcommand)]
    Duplicates(DuplicatesCommand),
    /// List the remotes
    Remotes,
    /// Add the remotes of an encrypted backup of the app, or of an rclone.conf
    Import {
        /// The file, or - for standard input. Without it, the rclone.conf of rclone
        file: Option<PathBuf>,
    },
    /// List a folder
    Ls {
        /// For example drive:Photos/2024
        folder: Option<String>,
    },
    /// Upload files and folders
    Upload {
        /// Files and folders of this computer, and the remote folder to put them in
        #[arg(required = true, num_args = 2.., value_name = "FILE... REMOTE:FOLDER")]
        paths: Vec<String>,
        /// Update files that are there already and different
        #[arg(long)]
        replace: bool,
    },
    /// Download files and folders
    Download {
        /// Files and folders like drive:Photos/2024
        #[arg(required = true, value_name = "REMOTE:PATH")]
        from: Vec<String>,
        /// The folder to put them in
        #[arg(long, default_value = ".", value_name = "FOLDER")]
        to: PathBuf,
        /// Update files that are there already and different
        #[arg(long)]
        replace: bool,
    },
    /// Work here, without going to the background. This is what the system starts
    Run {
        /// Write only to the log
        #[arg(long, hide = true)]
        quiet: bool,
    },
}

#[derive(Subcommand)]
enum CacheCommand {
    /// Look for new pictures and videos right away, in one folder or all chosen ones
    Now { folder: Option<String> },
    /// Cache a remote or a folder, for example drive:Photos
    Add {
        #[arg(required_unless_present = "all")]
        folders: Vec<String>,
        /// Cache all online remotes
        #[arg(long, conflicts_with = "folders")]
        all: bool,
    },
    /// Stop caching a remote or a folder. The copies that are there stay
    Remove {
        #[arg(required_unless_present = "all")]
        folders: Vec<String>,
        /// Don't cache all online remotes any more, only the chosen folders
        #[arg(long, conflicts_with = "folders")]
        all: bool,
    },
    /// Show what is cached
    List,
    /// Make the copies that are there again with the settings of now, in one folder or all chosen ones
    Refresh { folder: Option<String> },
    /// Show or change formats, sizes and quality
    Config(CacheConfig),
}

#[derive(Subcommand)]
enum DuplicatesCommand {
    /// Look for folders with the same pictures right away
    Check,
    /// Show what was found last
    List,
    /// Show or change the settings
    Config(DuplicatesConfig),
}

/// The options that were used, one for every setting.
struct Changes {
    values: Vec<(&'static Setting, String)>,
    edit: bool,
}

struct CacheConfig(Changes);
struct DuplicatesConfig {
    changes: Changes,
    leave_out: Vec<String>,
    include: Vec<String>,
}

fn changes(matches: &ArgMatches, settings: &'static [Setting]) -> Changes {
    Changes { values: settings::given(matches, settings), edit: matches.get_flag("edit") }
}

impl FromArgMatches for CacheConfig {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        Ok(Self(changes(matches, settings::CACHE)))
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Args for CacheConfig {
    fn augment_args(command: clap::Command) -> clap::Command {
        settings::add_options(command, settings::CACHE)
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        Self::augment_args(command)
    }
}

impl FromArgMatches for DuplicatesConfig {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let all = |name: &str| matches.get_many::<String>(name).into_iter().flatten().cloned().collect();
        Ok(Self {
            changes: changes(matches, settings::DUPLICATES),
            leave_out: all("leave-out"),
            include: all("include"),
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Args for DuplicatesConfig {
    fn augment_args(command: clap::Command) -> clap::Command {
        let folder = |name: &'static str, help: &'static str| {
            let arg = clap::Arg::new(name).long(name).value_name("REMOTE:FOLDER").help(help);
            arg.action(clap::ArgAction::Append)
        };
        settings::add_options(command, settings::DUPLICATES)
            .arg(folder("leave-out", "Never compare this folder and what is in it"))
            .arg(folder("include", "Compare a folder again that was left out"))
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        Self::augment_args(command)
    }
}

/// Doesn't end with an error when `head` or `less` has read enough.
fn print(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn parse_place(text: &str) -> Result<Place, String> {
    match text.split_once(':') {
        Some((remote, path)) if !remote.trim().is_empty() => Ok(Place::new(remote, path)),
        _ => Err(format!("\"{text}\" has no remote. Write it like drive:Photos/2024. \"mrc remotes\" lists them")),
    }
}

struct App {
    paths: DesktopPaths,
    /// The options that lead to the same folders, for starting the service.
    options: Vec<String>,
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build();
    let result = match runtime {
        Ok(runtime) => {
            let result = runtime.block_on(App::new(cli.data_dir).run(cli.command));
            runtime.shutdown_background();
            result
        }
        Err(e) => Err(e.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

impl App {
    fn new(data_dir: Option<PathBuf>) -> Self {
        let data_dir = data_dir.map(|dir| std::path::absolute(&dir).unwrap_or(dir));
        let options = match &data_dir {
            Some(dir) => vec!["--data-dir".to_string(), dir.to_string_lossy().into_owned()],
            None => Vec::new(),
        };
        Self { paths: DesktopPaths::resolve(data_dir.as_deref(), None), options }
    }

    async fn run(&self, command: Command) -> Result<(), String> {
        match command {
            Command::Start => self.start().await,
            Command::Stop => self.stop().await,
            Command::Status => {
                self.show_status();
                Ok(())
            }
            Command::Suspend => self.suspend(true),
            Command::Resume => self.suspend(false),
            Command::Logs { follow, lines } => self.logs(follow, lines).await,
            Command::Install => self.install().await,
            Command::Uninstall => {
                let unit = systemd::Unit::new();
                if !unit.is_installed() {
                    return Err("The service isn't installed".to_string());
                }
                unit.uninstall()?;
                println!("The service has stopped and doesn't start with the system any more");
                Ok(())
            }
            Command::Run { quiet } => self.run_service(quiet).await,
            Command::Cache(command) => self.cache(command).await,
            Command::Duplicates(command) => self.duplicates(command).await,
            Command::Remotes => self.list_remotes(self.open().await?.as_ref()).await,
            Command::Import { file } => self.import(file).await,
            Command::Ls { folder } => {
                let backend = self.open().await?;
                match folder {
                    Some(folder) => files::list(backend.as_ref(), &parse_place(&folder)?).await,
                    None => self.list_remotes(backend.as_ref()).await,
                }
            }
            Command::Upload { paths, replace } => self.upload(paths, replace).await,
            Command::Download { from, to, replace } => {
                let from = from.iter().map(|f| parse_place(f)).collect::<Result<Vec<_>, _>>()?;
                let backend = self.open().await?;
                files::download(&backend, &from, &to, replace, self.paths.load_settings().parallel_downloads).await
            }
        }
    }

    /// Opens the vault.
    async fn open(&self) -> Result<Arc<dyn RcloneBackend>, String> {
        let backend: Arc<dyn RcloneBackend> =
            Arc::new(FfiRcloneBackend::load(None).map_err(|e| e.to_string())?);
        self.paths.open_vault(backend.as_ref()).await?;
        let settings = self.paths.load_settings();
        let limits = backend.set_transfer_limits(settings.parallel_uploads, settings.parallel_downloads).await;
        limits.map_err(|e| e.to_string())?;
        Ok(backend)
    }

    fn change(&self, change: impl FnOnce(&mut DesktopSettings)) -> Result<DesktopSettings, String> {
        self.paths.change_settings(change).map_err(|e| format!("The settings can't be saved: {e}"))
    }

    // --- Service ---

    async fn run_service(&self, quiet: bool) -> Result<(), String> {
        let lock = self.paths.become_service().map_err(|e| e.to_string())?;
        let Some(_lock) = lock else { return Err("mrc is already running".to_string()) };
        service::stop_on_signals();
        // Everything else on this computer goes first.
        unsafe { libc::nice(10) };
        let backend = match self.open().await {
            Ok(backend) => backend,
            Err(e) => {
                service::Log::new(&self.paths, false).add(&format!("mrc can't start: {e}"));
                return Err(e);
            }
        };
        let result = service::run(self.paths.clone(), backend, Mode::Service, !quiet, &mut |_| {}).await;
        unsafe {
            // A video that is still being converted would go on for a long time.
            if libc::getpgrp() == libc::getpid() {
                libc::kill(0, libc::SIGTERM);
            }
        }
        result.map(|_| ())
    }

    /// The status of the running service.
    fn service(&self) -> Option<Status> {
        let status = self.paths.is_service_running().then(|| service::read_status(&self.paths))?;
        (!status.once).then_some(status)
    }

    async fn start(&self) -> Result<(), String> {
        if self.service().is_some() {
            println!("mrc is already running");
            return Ok(());
        }
        let unit = systemd::Unit::new();
        let asked_at = now_millis();
        if unit.is_installed() && self.options.is_empty() {
            unit.start()?;
            self.wait_for_start(asked_at, None).await?;
        } else {
            std::fs::create_dir_all(self.paths.service_dir()).map_err(|e| e.to_string())?;
            let child = systemd::start_detached(&self.paths, &self.options)?;
            self.wait_for_start(asked_at, Some(child)).await?;
        }
        println!("mrc is running in the background");
        self.show_hints().await;
        if !unit.is_installed() {
            println!("\"mrc install\" has the system start it, also after a restart");
        }
        Ok(())
    }

    async fn wait_for_start(&self, asked_at: i64, mut child: Option<std::process::Child>) -> Result<(), String> {
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(30) {
            if self.service().is_some_and(|s| s.started_at >= asked_at) {
                return Ok(());
            }
            if child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None))) {
                let error = std::fs::read_to_string(self.paths.service_dir().join("start.log"));
                let error = error.unwrap_or_default();
                return Err(format!("mrc couldn't start. {}", error.trim()));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err("mrc doesn't answer. \"mrc logs\" may tell why".to_string())
    }

    /// What is missing before there is something to do.
    async fn show_hints(&self) {
        let config = self.paths.load_settings().media_cache_config;
        if !config.enabled || !config.all_remotes && config.locations.is_empty() {
            println!("Nothing is cached yet. Choose something with \"mrc cache add drive:Photos\"");
        }
    }

    async fn stop(&self) -> Result<(), String> {
        if self.service().is_none() {
            println!("mrc isn't running");
            return Ok(());
        }
        service::send(&self.paths, &Request::Stop)?;
        let begin = Instant::now();
        while self.paths.is_service_running() {
            if begin.elapsed() > Duration::from_secs(30) {
                return Err("mrc is still finishing something. \"mrc status\" tells when it has stopped".to_string());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        println!("mrc has stopped");
        Ok(())
    }

    async fn install(&self) -> Result<(), String> {
        let unit = systemd::Unit::new();
        if !unit.is_installed() && self.service().is_some() {
            self.stop().await?;
        }
        let asked_at = now_millis();
        let notes = unit.install(&self.options)?;
        self.wait_for_start(asked_at, None).await?;
        println!("mrc is running in the background and starts with the system");
        for note in notes {
            println!("{note}");
        }
        self.show_hints().await;
        Ok(())
    }

    fn suspend(&self, suspend: bool) -> Result<(), String> {
        self.paths.change_settings(|s| s.suspend_jobs = suspend).map_err(|e| e.to_string())?;
        match suspend {
            true => println!("Background jobs are suspended. \"mrc resume\" goes on with them"),
            false => println!("Background jobs go on"),
        }
        Ok(())
    }

    fn show_status(&self) {
        let running = self.paths.is_service_running();
        let status = service::read_status(&self.paths);
        if !running {
            println!("mrc isn't running. Start it with \"mrc start\"");
            if let Some(last) = status.last_look {
                println!("Looked for new files last: {}", show_time(last));
            }
            return;
        }
        if status.once {
            println!("The service isn't running, but another mrc command is working:");
            println!("  {}", progress(&status));
            return;
        }
        println!("mrc {} has been running since {}", status.version, show_time(status.started_at));
        let line = |what: &str, text: &str| println!("  {what:<14}{text}");
        if status.suspended {
            line("Suspended", "everything waits until \"mrc resume\"");
        }
        if !status.caching {
            line("Caching", "off");
        } else if status.places.is_empty() {
            line("Caching", "no places chosen yet, \"mrc cache add\" adds one");
        } else {
            line("Caching", &status.places.join(", "));
        }
        if status.busy {
            line("Now", &progress(&status));
        } else if let Some(next) = status.next_look {
            let last = status.last_look.map_or("never".to_string(), show_time);
            line("Looked", &format!("{last}, next time {}", show_time(next.max(now_millis()))));
        }
        let found = match (&status.checking, status.last_check) {
            (Some(step), _) => format!("checking, {step}"),
            (None, Some(at)) => {
                let groups = if status.groups == 1 { "group" } else { "groups" };
                format!("{} {groups} found, checked {}", status.groups, show_time(at))
            }
            (None, None) => "not checked yet".to_string(),
        };
        line("Duplicates", &format!("{found}{}", if status.daily_duplicates { "" } else { " (daily check is off)" }));
        if !status.ffmpeg {
            line("Videos", "need ffmpeg, which isn't installed. Only pictures are cached");
        }
        for (i, problem) in status.problems.iter().take(5).enumerate() {
            line(if i == 0 { "Problems" } else { "" }, &format!("{}  {}", show_time(problem.at), problem.text));
        }
    }

    async fn logs(&self, follow: bool, lines: usize) -> Result<(), String> {
        let path = service::log_path(&self.paths);
        let text = std::fs::read(&path).map_err(|_| "There is no log yet".to_string())?;
        let mut shown = text.len();
        let mut text = String::from_utf8_lossy(&text).into_owned();
        if text.lines().count() < lines {
            let older = std::fs::read(path.with_extension("log.1")).unwrap_or_default();
            text.insert_str(0, &String::from_utf8_lossy(&older));
        }
        let all: Vec<&str> = text.lines().collect();
        for line in &all[all.len().saturating_sub(lines)..] {
            print(&format!("{line}\n"));
        }
        while follow {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let Ok(text) = std::fs::read(&path) else { continue };
            // The log begins again when it is long.
            let new = if text.len() < shown { &text[..] } else { &text[shown..] };
            let _ = std::io::stdout().write_all(new);
            shown = text.len();
        }
        Ok(())
    }

    /// Has the service do something and waits for it, or does it here when there is none.
    async fn work(&self, request: Request) -> Result<Status, String> {
        if self.paths.load_settings().suspend_jobs {
            return Err("Background jobs are suspended. \"mrc resume\" goes on with them".to_string());
        }
        let terminal = std::io::stderr().is_terminal();
        let mut last = String::new();
        let mut show = |status: &Status| {
            let text = progress(status);
            if terminal && text != last {
                eprint!("\r\x1b[K{text}");
                let _ = std::io::stderr().flush();
                last = text;
            }
        };
        let result = match self.paths.become_service().map_err(|e| e.to_string())? {
            Some(_lock) => {
                let backend = self.open().await?;
                service::run(self.paths.clone(), backend, Mode::Once(request), false, &mut show).await
            }
            None if self.service().is_none() => {
                Err("Another mrc command is working. \"mrc status\" shows what it does".to_string())
            }
            None => self.follow(&service::send(&self.paths, &request)?, &mut show).await,
        };
        if terminal {
            eprint!("\r\x1b[K");
        }
        result
    }

    async fn follow(&self, id: &str, show: &mut dyn FnMut(&Status)) -> Result<Status, String> {
        let begin = Instant::now();
        let mut is_taken = false;
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let status = self.service().ok_or("The service has stopped")?;
            is_taken |= status.taken.iter().any(|t| t == id);
            if is_taken {
                show(&status);
                if !status.busy && status.checking.is_none() {
                    return Ok(status);
                }
            } else if begin.elapsed() > Duration::from_secs(30) {
                return Err("The service doesn't answer. \"mrc logs\" may tell why".to_string());
            }
        }
    }

    // --- Cache ---

    async fn cache(&self, command: CacheCommand) -> Result<(), String> {
        match command {
            CacheCommand::Now { folder } => self.cache_now(folder, Request::Look).await,
            CacheCommand::Refresh { folder } => self.cache_now(folder, Request::Refresh).await,
            CacheCommand::Add { folders, all } => self.cache_add(folders, all).await,
            CacheCommand::Remove { folders, all } => self.cache_remove(folders, all),
            CacheCommand::List => {
                show_cached(&self.paths.load_settings().media_cache_config);
                Ok(())
            }
            CacheCommand::Config(CacheConfig(changes)) => {
                self.configure(settings::CACHE, changes, |_| Ok(()))?;
                Ok(())
            }
        }
    }

    async fn cache_now(&self, folder: Option<String>, request: fn(Vec<Place>) -> Request) -> Result<(), String> {
        let config = self.paths.load_settings().media_cache_config;
        if !config.enabled || !config.all_remotes && config.locations.is_empty() {
            return Err("Nothing is cached yet. Choose something with \"mrc cache add drive:Photos\"".to_string());
        }
        let places = match &folder {
            Some(folder) => {
                let place = parse_place(folder)?;
                if !config.covers(&place.remote, &place.path) {
                    return Err(format!("{folder} isn't one of the cached places. Add it with \"mrc cache add {folder}\""));
                }
                self.check_place(self.open().await?.as_ref(), &place).await?;
                vec![place]
            }
            None => Vec::new(),
        };
        let begin = now_millis();
        let status = self.work(request(places)).await?;
        let problems: Vec<_> = status.problems.iter().filter(|p| p.at >= begin).collect();
        match status.processed {
            0 if problems.is_empty() => println!("Everything is cached already"),
            0 => {}
            1 => println!("Done, 1 file"),
            n => println!("Done, {n} files"),
        }
        for problem in &problems {
            eprintln!("  {}", problem.text);
        }
        if problems.is_empty() { Ok(()) } else { Err("Not everything could be cached".to_string()) }
    }

    /// An online folder that is there.
    async fn check_place(&self, backend: &dyn RcloneBackend, place: &Place) -> Result<(), String> {
        let remotes = backend.list_remotes().await.map_err(|e| e.to_string())?;
        let Some(remote) = remotes.iter().find(|r| r.name == place.remote) else {
            return Err(format!("There is no remote \"{}\". \"mrc remotes\" lists them", place.remote));
        };
        if is_local(remote) {
            return Err(format!("{} is on this computer. Files on this device are never cached or compared", place.remote));
        }
        match backend.list(&place.remote, &place.path).await {
            Err(e) if is_missing_error(&e.to_string()) => Err(format!("{} isn't there", show_place(place))),
            Err(e) => Err(format!("{} can't be opened: {e}", show_place(place))),
            Ok(_) => Ok(()),
        }
    }

    async fn cache_add(&self, folders: Vec<String>, all: bool) -> Result<(), String> {
        let places = folders.iter().map(|f| parse_place(f)).collect::<Result<Vec<_>, _>>()?;
        if !all {
            let config = self.paths.load_settings().media_cache_config;
            if config.enabled && config.all_remotes {
                println!("All online remotes are cached already. \"mrc cache remove --all\" goes back to chosen folders");
                return Ok(());
            }
            let backend = self.open().await?;
            for place in &places {
                self.check_place(backend.as_ref(), place).await?;
            }
        }
        let saved = self.change(|s| {
            let config = &mut s.media_cache_config;
            if all {
                config.all_remotes = true;
            } else {
                config.all_remotes = false;
                for place in places {
                    if !config.covers(&place.remote, &place.path) {
                        config.locations.push(place);
                    }
                }
            }
            config.enabled = true;
        })?;
        show_cached(&saved.media_cache_config);
        if self.service().is_some() {
            println!("The service begins with it now");
        } else {
            println!("\"mrc cache now\" makes the copies here, \"mrc start\" in the background");
        }
        Ok(())
    }

    fn cache_remove(&self, folders: Vec<String>, all: bool) -> Result<(), String> {
        let places = folders.iter().map(|f| parse_place(f)).collect::<Result<Vec<_>, _>>()?;
        let config = self.paths.load_settings().media_cache_config;
        for place in &places {
            if config.all_remotes {
                return Err("All online remotes are cached. Use \"mrc cache remove --all\" and add the ones you want".to_string());
            }
            if !config.locations.contains(place) {
                let outer = config.locations.iter().find(|l| l.contains(&place.remote, &place.path));
                return Err(match outer {
                    Some(l) => format!("{} is cached as a part of {}", show_place(place), show_place(l)),
                    None => format!("{} isn't one of the cached places", show_place(place)),
                });
            }
        }
        let saved = self.change(|s| {
            let config = &mut s.media_cache_config;
            if all {
                config.all_remotes = false;
            }
            config.locations.retain(|l| !places.contains(l));
        })?;
        show_cached(&saved.media_cache_config);
        println!("Copies that are there already stay");
        Ok(())
    }

    /// Shows the settings or changes them.
    fn configure(
        &self,
        table: &'static [Setting],
        changes: Changes,
        more: impl FnOnce(&mut DesktopSettings) -> Result<(), String>,
    ) -> Result<bool, String> {
        let now = self.paths.load_settings();
        let mut values = changes.values;
        if changes.edit {
            values.extend(settings::ask(table, &now, &mut std::io::stdin().lock(), &mut std::io::stdout())?);
        }
        // First on a copy, so that a mistake changes nothing.
        let mut new = now.clone();
        settings::apply(&mut new, &values)?;
        more(&mut new)?;
        let saved = if new == now {
            now.clone()
        } else {
            self.paths.save_changes(&now, &new).map_err(|e| format!("The settings can't be saved: {e}"))?
        };
        print(&settings::table(table, &saved));
        if new != now {
            let service = if self.service().is_some() { ". The service uses them from now on" } else { "" };
            println!("Saved{service}");
            let old = &now.media_cache_config;
            let new = &new.media_cache_config;
            if (old.image_settings_fingerprint(), old.video_settings_fingerprint())
                != (new.image_settings_fingerprint(), new.video_settings_fingerprint())
            {
                println!("This counts for new copies. \"mrc cache refresh\" makes the ones that are there again");
            }
        }
        Ok(new != now)
    }

    // --- Duplicates ---

    async fn duplicates(&self, command: DuplicatesCommand) -> Result<(), String> {
        match command {
            DuplicatesCommand::Check => {
                let config = self.paths.load_settings().media_cache_config;
                if !config.enabled || !config.all_remotes && config.locations.is_empty() {
                    return Err("Only cached folders are compared. Choose some with \"mrc cache add drive:Photos\"".to_string());
                }
                self.work(Request::CheckDuplicates).await?;
                self.list_duplicates();
                Ok(())
            }
            DuplicatesCommand::List => {
                self.list_duplicates();
                Ok(())
            }
            DuplicatesCommand::Config(config) => {
                let parse = |all: &[String]| all.iter().map(|f| parse_place(f)).collect::<Result<Vec<_>, _>>();
                let (leave_out, include) = (parse(&config.leave_out)?, parse(&config.include)?);
                if !leave_out.is_empty() {
                    let backend = self.open().await?;
                    for place in &leave_out {
                        self.check_place(backend.as_ref(), place).await?;
                    }
                }
                self.configure(settings::DUPLICATES, config.changes, |s| {
                    let excluded = &mut s.duplicates.excluded;
                    for place in include {
                        let i = excluded.iter().position(|l| *l == place);
                        excluded.remove(i.ok_or_else(|| format!("{} isn't left out", show_place(&place)))?);
                    }
                    excluded.extend(leave_out);
                    *s = DesktopSettings { duplicates: s.duplicates.normalized(), ..s.clone() };
                    Ok(())
                })?;
                for l in self.paths.load_settings().duplicates.excluded {
                    println!("  Left out: {}", show_place(&l));
                }
                Ok(())
            }
        }
    }

    fn list_duplicates(&self) {
        let found = list_found(&service::duplicates_dir(&self.paths), &self.paths.load_settings().duplicates);
        let Some(at) = found.last_checked else {
            println!("Not checked yet. \"mrc duplicates check\" does it now");
            return;
        };
        let by = found.checked_by.map(|by| format!(" by {by}")).unwrap_or_default();
        println!("Checked {}{by}", show_time(at));
        if found.not_cached > 0 {
            println!("{} folders have no small copies yet and were left out", found.not_cached);
        }
        if found.groups.is_empty() {
            println!("No folders with the same pictures");
            return;
        }
        for group in &found.groups {
            println!("\n{} folders with the same pictures:", group.folders.len());
            for pair in &group.pairs {
                let smaller = pair.left_images.min(pair.right_images);
                println!("  {}:{}", pair.remote, pair.left);
                println!("  {}:{}", pair.remote, pair.right);
                println!("    {} of {smaller} pictures match ({}%)", pair.matched, pair.percent());
            }
        }
        println!("\nTo look at them and delete one, open Duplicates in the desktop app. mrc deletes nothing");
    }

    // --- Remotes and files ---

    async fn list_remotes(&self, backend: &dyn RcloneBackend) -> Result<(), String> {
        let remotes = backend.list_remotes().await.map_err(|e| e.to_string())?;
        let width = remotes.iter().map(|r| r.name.chars().count()).max().unwrap_or(0);
        let mut text = String::new();
        for r in &remotes {
            let note = match r {
                r if is_local(r) => "on this computer".to_string(),
                r if r.is_crypt => format!("encrypted, in {}", r.target_remote),
                r => r.r#type.clone(),
            };
            text += &format!("{:<width$}  {note}\n", format!("{}:", r.name), width = width + 1);
        }
        print(&text);
        if remotes.iter().all(is_local) {
            println!("There are no online remotes yet. \"mrc import\" brings them over from the app or rclone");
        }
        Ok(())
    }

    async fn import(&self, file: Option<PathBuf>) -> Result<(), String> {
        let from_stdin = file.as_deref() == Some(Path::new("-"));
        let content = if from_stdin {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).map(|_| text)
        } else {
            let usual = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/rclone/rclone.conf");
            let file = file.unwrap_or_else(usual);
            std::fs::read_to_string(&file)
                .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", file.display())))
        };
        let content = content.map_err(|e| e.to_string())?;
        if content.contains("RCLONE_ENCRYPT_V0") {
            return Err("This rclone.conf has a password. Remove it with \"rclone config\" first, or use a backup of the app".to_string());
        }
        let text = content.trim();
        let is_backup = !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=\r\n".contains(&b));
        let count = if is_backup {
            let passphrase = read_passphrase(from_stdin)?;
            self.open().await?.import_pq_vault(&passphrase, text, true).await
        } else {
            self.open().await?.import_conf(&content, true).await
        };
        match count.map_err(|e| e.to_string())? {
            0 => return Err("There are no remotes in this file".to_string()),
            1 => println!("1 remote is here now"),
            n => println!("{n} remotes are here now"),
        }
        self.list_remotes(self.open().await?.as_ref()).await
    }

    async fn upload(&self, mut paths: Vec<String>, replace: bool) -> Result<(), String> {
        let to = parse_place(&paths.pop().unwrap_or_default())?;
        let sources: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let backend = self.open().await?;
        let settings = self.paths.load_settings();
        // Small copies are made from the files here, so that nobody has to download them for that.
        let manager = Arc::new(FolderMediaCacheManager::new(
            Arc::clone(&backend),
            Arc::new(RustMediaCompressor),
            &self.paths.cache_dir,
            Some(self.paths.default_local_root.clone()),
        ));
        let copies = PriorityMediaCacheScheduler::new(
            manager,
            Handle::current(),
            settings.media_cache_config.clone(),
            Arc::new(|_, _, _| {}),
            Arc::new(|_, _, _| {}),
            Arc::new(|_| {}),
        );
        let on_sent = |local: &Path, path: &str| copies.add_uploaded(&to.remote, path, local.to_path_buf(), true);
        let result = files::upload(&backend, &sources, &to, replace, settings.parallel_uploads, &on_sent).await;
        copies.finish_uploads(&to.remote);
        while !copies.is_idle() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        result
    }
}

fn is_local(remote: &RemoteInfo) -> bool {
    remote.is_default_local || remote.is_local_storage || remote.name == LOCAL_REMOTE
}

fn progress(status: &Status) -> String {
    if status.suspended {
        return "Waiting, background jobs are suspended".to_string();
    }
    if let Some(step) = &status.checking {
        return format!("Checking for duplicates, {step}");
    }
    match (status.scanning, status.total) {
        (_, 0) => "Looking for new files".to_string(),
        (true, total) => format!("{} of {total} files, still looking for more", status.processed),
        (false, total) => format!("{} of {total} files", status.processed),
    }
}

fn show_cached(config: &MediaCacheConfig) {
    if !config.enabled {
        println!("Caching is off");
    } else if config.all_remotes {
        println!("All online remotes are cached");
    } else if config.locations.is_empty() {
        println!("Nothing is cached yet");
    } else {
        println!("Cached with everything in them:");
        for l in &config.locations {
            println!("  {}", show_place(l));
        }
    }
}

/// Asks without showing what is typed. `MRC_PASSPHRASE` is for scripts.
fn read_passphrase(stdin_is_used: bool) -> Result<String, String> {
    if let Ok(passphrase) = std::env::var("MRC_PASSPHRASE") {
        return Ok(passphrase);
    }
    let input = std::io::stdin();
    if stdin_is_used || !input.is_terminal() {
        return Err("The backup has a passphrase. Put it into MRC_PASSPHRASE, or run this in a terminal".to_string());
    }
    eprint!("Passphrase of the backup: ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let read = unsafe {
        let mut shown: libc::termios = std::mem::zeroed();
        let known = libc::tcgetattr(0, &mut shown) == 0;
        let mut hidden = shown;
        hidden.c_lflag &= !libc::ECHO;
        if known {
            libc::tcsetattr(0, libc::TCSANOW, &hidden);
        }
        let read = input.read_line(&mut line);
        if known {
            libc::tcsetattr(0, libc::TCSANOW, &shown);
        }
        read
    };
    eprintln!();
    read.map_err(|e| e.to_string())?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}
