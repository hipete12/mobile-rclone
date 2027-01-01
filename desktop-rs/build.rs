fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_STATIC_BRIDGE").is_some() {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!("cargo:rerun-if-changed=native/librclonebridge.a");
        println!("cargo:rustc-link-search=native={dir}/native");
        println!("cargo:rustc-link-lib=static=rclonebridge");
        println!("cargo:rustc-link-lib=resolv");
    }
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
