fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/muxify.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/muxify.ico")
            .set("ProductName", "Muxify")
            .set("FileDescription", "Muxify movie track editor")
            .set("CompanyName", env!("CARGO_PKG_AUTHORS"))
            .set("Author", env!("CARGO_PKG_AUTHORS"))
            .set("Website", env!("CARGO_PKG_HOMEPAGE"))
            .set("License", env!("CARGO_PKG_LICENSE"))
            .set("LegalCopyright", "Copyright (c) 2026 Araz Gray")
            .set("Comments", "MIT License · https://arazgray.com")
            .compile()
            .expect("embed Muxify's Windows icon");
    }
}
