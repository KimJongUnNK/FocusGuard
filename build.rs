// Windows: Icon, Versionsinfo und Manifest (Admin-Rechte, DPI, moderne Steuerelemente) in die exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Statische C-Laufzeit (.cargo/config.toml) bringt keine PDBs mit: Hinweis LNK4099 ist harmlos.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/ignore:4099");
        }
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Focus Guard");
        res.set("FileDescription", "Focus Guard");
        res.set("CompanyName", "Focus Guard");
        res.set("LegalCopyright", "© 2026 Geek (MIT)");
        res.set_manifest_file("assets/app.manifest");
        if let Err(e) = res.compile() {
            panic!("Windows-Ressourcen: {e}");
        }
    }
}
