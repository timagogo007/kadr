fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=windows.manifest");
        let windows =
            tauri_build::WindowsAttributes::new().app_manifest(include_str!("windows.manifest"));
        if let Err(error) =
            tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        {
            panic!("Tauri build configuration: {error:#}");
        }
    }
}
