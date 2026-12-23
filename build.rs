// Icon, version and manifest of the exe.
fn main() {
    println!("cargo:rerun-if-changed=assets");
    winresource::WindowsResource::new()
        .set_icon_with_id("assets/app.ico", "1")
        .set_icon_with_id("assets/suspended.ico", "2")
        .set_manifest_file("assets/app.manifest")
        .set("ProductName", "EVE-X-Preview")
        .set("FileDescription", "EVE-X-Preview")
        .compile()
        .expect("resources");
}
