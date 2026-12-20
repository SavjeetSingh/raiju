//! Gives raiju.exe its icon, name and version on Windows.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/raiju.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/raiju.ico")
        .set("ProductName", "Raiju")
        // Windows shows this one as the app's name.
        .set("FileDescription", "Raiju")
        .compile()
        .expect("the icon goes into raiju.exe");
}
