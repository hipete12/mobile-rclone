fn main() {
    #[cfg(windows)]
    {
        let ico = std::path::Path::new("assets/icon.ico");
        if ico.exists() {
            let mut res = winres::WindowsResource::new();
            res.set_icon("assets/icon.ico");
            res.set("ProductName", "mobile-rclone Desktop");
            res.set("FileDescription", "Post-Quantum rclone Desktop File Navigator");
            if let Err(err) = res.compile() {
                println!("cargo:warning=winres icon compile skipped: {}", err);
            }
        }
    }
}
