fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico").set("ProductName", "Rusel").set("FileDescription", "Rusel");
        // Shown under Properties > Details, also for a renamed or resold copy.
        let (author, home) = (std::env::var("CARGO_PKG_AUTHORS").unwrap(), std::env::var("CARGO_PKG_REPOSITORY").unwrap());
        r.set("CompanyName", &author).set("LegalCopyright", &format!("Copyright © 2026 {author}. Free, not for resale.")).set("Comments", &format!("Official downloads, free of charge: {home}"));
        r.set("OriginalFilename", "rusel.exe");
        if let Err(e) = r.compile() {
            println!("cargo:warning=no program icon: {e}");
        }
    }
}
