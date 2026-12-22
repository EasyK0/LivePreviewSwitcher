// Icon, version and manifest of the exe. Every variant has its own icon colour.
fn main() {
    let on = |f: &str| std::env::var_os(format!("CARGO_FEATURE_{f}")).is_some();
    let variant = if on("NEW") { "new" } else if on("DPS") { "ultimate" } else if on("SYSTEMS") { "systems" } else { "high" };
    println!("cargo:rerun-if-changed=assets");
    winresource::WindowsResource::new()
        .set_icon_with_id(&format!("assets/{variant}.ico"), "1")
        .set_icon_with_id("assets/suspended.ico", "2")
        .set_manifest_file("assets/app.manifest")
        .set("ProductName", "EVE-X-Preview")
        .set("FileDescription", &format!("EVE-X-Preview {variant}"))
        .compile()
        .expect("resources");
}
