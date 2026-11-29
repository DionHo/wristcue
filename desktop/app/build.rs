// Embeds the icon into Slidecue.exe. Only when building on Windows for Windows: the
// resource compiler isn't available when type-checking the Windows target on Linux.
fn main() {
    let target_windows = std::env::var("CARGO_CFG_TARGET_OS").map(|os| os == "windows").unwrap_or(false);
    if cfg!(windows) && target_windows {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/slidecue.ico");
        res.set("ProductName", "Slidecue");
        res.set("FileDescription", "Slidecue – Apple Watch presentation remote");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the icon: {e}");
        }
    }
}
