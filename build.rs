fn main() {
    println!("cargo:rerun-if-changed=assets/ghast_launcher.ico");
    println!("cargo:rerun-if-changed=assets/ghast_crown.png");
    println!("cargo:rerun-if-changed=assets/index.html");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/ghast_launcher.ico");
        res.set("ProductName", "GhastMC Launcher");
        res.set("FileDescription", "GhastMC Resmi Client Başlatıcısı");
        res.set("InternalName", "GhastLauncher");
        res.set("OriginalFilename", "GhastLauncher.exe");
        res.set("CompanyName", "GhastMC");
        res.set("LegalCopyright", "Copyright (c) 2026 GhastMC");
        res.compile().expect("Windows icon/version resource compilation failed");
    }
}
