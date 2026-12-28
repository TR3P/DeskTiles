fn main() {
    println!("cargo:rerun-if-changed=assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/DeskTiles.ico");
    res.set_manifest_file("assets/app.manifest");
    res.set("ProductName", "DeskTiles");
    res.set("FileDescription", "DeskTiles");
    res.set("ProductVersion", &std::env::var("CARGO_PKG_VERSION").unwrap());
    res.set("LegalCopyright", "Copyright (c) 2026 DeskTiles contributors");
    res.compile().expect("could not embed the icon and manifest");
}
