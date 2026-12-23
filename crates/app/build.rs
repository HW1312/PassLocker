fn main() {
    println!("cargo:rerun-if-changed=assets/passlocker.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/passlocker.ico")
            .set("ProductName", "PassLocker")
            .set("FileDescription", "PassLocker")
            .compile()
            .expect("Embed icon and version info");
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
