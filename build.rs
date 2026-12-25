fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/muxify.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/muxify.ico")
            .set("ProductName", "Muxify")
            .set("FileDescription", "Muxify movie track editor")
            .compile()
            .expect("embed Muxify's Windows icon");
    }
}
