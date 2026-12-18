use std::{env, fs, path::PathBuf, process::Command};

// Native Windows .res records, accepted directly by rust-lld and link.exe.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for word in [0xffff, kind, 0xffff, id, 0, 0, 0, 0, 0, 0, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn window_icon() {
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0];
    // 32-bit DIB with a separate transparent mask, solid black like theme::logo.
    let mut image = Vec::new();
    for value in [40u32, 32, 64, 0x00200001, 0, 4096, 0, 0, 0, 0] {
        image.extend(value.to_le_bytes());
    }
    image.extend([0, 0, 0, 255].repeat(32 * 32));
    image.extend([0; 128]);
    group.extend((image.len() as u32).to_le_bytes());
    group.extend(1u16.to_le_bytes());
    resource(&mut res, 3, 1, &image);
    resource(&mut res, 14, 1, &group);
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("Iksap.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bin=Iksap={}", path.display());
}

fn main() {
    println!("cargo:rerun-if-changed=src/preview");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    window_icon();
    // .NET Framework и метаданные WinRT входят в Windows 10/11.
    let windows = PathBuf::from(env::var_os("SystemRoot").unwrap());
    let fx = windows.join(r"Microsoft.NET\Framework64\v4.0.30319");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("IksapPreview.exe");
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
