fn main() {
    println!("cargo:rerun-if-changed=assets/mystify.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("assets/mystify.ico").set("ProductName", "Mystify").set("FileDescription", "Mystify").compile().expect("the icon of the app");
}
