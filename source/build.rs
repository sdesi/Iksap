use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/preview");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // .NET Framework и метаданные WinRT входят в Windows 10/11.
    let windows = PathBuf::from(env::var_os("SystemRoot").unwrap());
    let fx = windows.join(r"Microsoft.NET\Framework64\v4.0.30319");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("StudioPreview.exe");
    let mut csc = Command::new(fx.join("csc.exe"));
    csc.args([
        "/nologo",
        "/utf8output",
        "/target:winexe",
        "/platform:x64",
        "/optimize+",
        "/codepage:65001",
    ]);
    csc.arg("/r:System.Xaml.dll")
        .arg("/r:System.Web.Extensions.dll")
        .arg(format!("/out:{}", out.display()));
    for name in [
        "PresentationCore",
        "PresentationFramework",
        "WindowsBase",
        "UIAutomationClient",
        "UIAutomationTypes",
    ] {
        csc.arg(format!(r"/r:{}\WPF\{name}.dll", fx.display()));
    }
    for name in ["System.Runtime", "System.Runtime.WindowsRuntime"] {
        let path = windows.join(r"Microsoft.NET\assembly\GAC_MSIL").join(name);
        let dll = fs::read_dir(path)
            .unwrap()
            .flatten()
            .map(|dir| dir.path().join(format!("{name}.dll")))
            .find(|f| f.is_file())
            .expect("Не найдена библиотека .NET Framework");
        csc.arg(format!("/r:{}", dll.display()));
    }
    for name in ["Data", "Storage", "Foundation", "Graphics"] {
        csc.arg(format!(r"/r:{}\System32\WinMetadata\Windows.{name}.winmd", windows.display()));
    }
    for file in fs::read_dir("src/preview").unwrap().flatten() {
        let path = file.path();
        if path.extension().is_some_and(|e| e == "cs") {
            csc.arg(path);
        }
    }
    let result = csc.output().expect("Не удалось запустить компилятор .NET Framework");
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
