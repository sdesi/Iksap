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
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let logo = "assets/iksap-logo.svg";
    println!("cargo:rerun-if-changed={logo}");
    let svg = resvg::usvg::Tree::from_data(
        &fs::read(logo).unwrap(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let sizes = [16, 20, 24, 32, 48, 64, 128, 256];
    let mut group = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut ico = group.clone();
    let mut pixels = Vec::new();
    for (i, n) in sizes.into_iter().enumerate() {
        let mut bitmap = resvg::tiny_skia::Pixmap::new(n, n).unwrap();
        // Leave a pixel-aligned margin around the mark at each Windows icon size.
        let margin = (n as f32 / 16.0).round();
        let size = svg.size();
        let scale = (n as f32 - 2.0 * margin) / size.width().max(size.height());
        resvg::render(
            &svg,
            resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(margin, margin),
            &mut bitmap.as_mut(),
        );
        let png = bitmap.encode_png().unwrap();
        if n == 64 {
            fs::write(dir.join("logo.png"), &png).unwrap();
        }
        let id = (i + 1) as u16;
        let mut entry = vec![n as u8, n as u8, 0, 0, 1, 0, 32, 0];
        entry.extend((png.len() as u32).to_le_bytes());
        group.extend(&entry);
        group.extend(id.to_le_bytes());
        ico.extend(&entry);
        ico.extend(((6 + sizes.len() * 16 + pixels.len()) as u32).to_le_bytes());
        resource(&mut res, 3, id, &png);
        pixels.extend(png);
    }
    ico.extend(pixels);
    fs::write(dir.join("IksapPreview.ico"), ico).unwrap();
    resource(&mut res, 14, 1, &group);
    let path = dir.join("Iksap.res");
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
        "/resource:src/preview/Highlight.js,Highlight.js",
    ]);
    csc.arg("/r:System.Xaml.dll")
        .arg(format!(
            "/win32icon:{}",
            out.with_extension("ico").display()
        ))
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
        csc.arg(format!(
            r"/r:{}\System32\WinMetadata\Windows.{name}.winmd",
            windows.display()
        ));
    }
    for file in fs::read_dir("src/preview").unwrap().flatten() {
        let path = file.path();
        if path.extension().is_some_and(|e| e == "cs") {
            csc.arg(path);
        }
    }
    let result = csc
        .output()
        .expect("Не удалось запустить компилятор .NET Framework");
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
