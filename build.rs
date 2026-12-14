fn main() {
    #[cfg(windows)]
    {
        let ico_path = std::path::Path::new("assets/app.ico");
        if ico_path.is_file() {
            println!("cargo:rerun-if-changed=assets/app.ico");
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/app.ico");
            res.set("ProductName", "Antigravity Gemini Harness");
            res.set("FileDescription", "Antigravity Gemini Harness");
            if let Err(e) = res.compile() {
                println!("cargo:warning=winresource compile skipped: {e}");
            }
        }
    }
}
