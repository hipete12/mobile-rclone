#[cfg(unix)]
fn main() -> std::process::ExitCode {
    mobile_rclone_desktop::mrc::main()
}

#[cfg(not(unix))]
fn main() {
    eprintln!("mrc runs on Linux. Use the desktop app here.");
    std::process::exit(1);
}
