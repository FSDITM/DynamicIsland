fn main() {
    println!("cargo:rerun-if-changed=src/DynamicIsland.App/Resources/AppIcon.ico");
    winresource::WindowsResource::new()
        .set_icon("src/DynamicIsland.App/Resources/AppIcon.ico")
        .set("CompanyName", "FSDITM")
        .set("ProductName", "DynamicIsland")
        .set("FileDescription", "DynamicIsland")
        .set("OriginalFilename", "DynamicIsland.exe")
        .set("ProductVersion", env!("CARGO_PKG_VERSION"))
        .compile()
        .expect("Не удалось собрать ресурсы приложения");
}
