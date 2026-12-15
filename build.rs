use std::{env, fs, io, path::PathBuf, process::Command};

fn windows_resources() -> io::Result<()> {
    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon("app_icon.ico")
        .set("ProductName", "AI Usage")
        .set("FileDescription", "AI Usage Telemetry");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return resources.compile();
    }

    // GNU windres splits absolute include paths containing spaces when forwarding
    // them to the preprocessor. Keep every input name relative to OUT_DIR.
    println!("cargo:rerun-if-env-changed=WINDRES");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::copy("app_icon.ico", out.join("app_icon.ico"))?;
    resources.write_resource_file(out.join("app.rc"))?;
    let compiler = env::var_os("WINDRES").unwrap_or_else(|| "windres".into());
    let status = Command::new(compiler)
        .current_dir(&out)
        .args(["--target", "pe-x86-64", "app.rc", "app.o"])
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("windres failed with {status}")));
    }
    println!("cargo:rustc-link-arg={}", out.join("app.o").display());
    Ok(())
}

fn main() {
    println!("cargo:rerun-if-changed=app_icon.ico");
    windows_resources().expect("Windows resources");
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint dashboard");
}
