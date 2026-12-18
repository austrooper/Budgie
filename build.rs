// Windows version information and icon for wisperclone-rs.exe (product name "Budgie"), so the file
// shows what it is in Explorer and code signing can check the product name and version.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/budgie.ico")
            .set("ProductName", "Budgie")
            .set("FileDescription", "Budgie push-to-talk dictation")
            .set("CompanyName", "austrooper")
            .set("LegalCopyright", "Copyright (c) 2026 austrooper. MIT licence.");
        res.compile().expect("Windows resources");
    }
}
