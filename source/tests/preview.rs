#![cfg(windows)]

use std::process::Command;

#[test]
fn local_previews_without_editors() {
    // Проверяем декодер и закрытие превью без показа окна и регистрации пробела.
    let result = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", include_str!("preview.ps1")])
        .env("IKSAP_TEST_ASSEMBLY", concat!(env!("OUT_DIR"), "/IksapPreview.exe"))
        .env("IKSAP_TEST_PROGRAM", env!("CARGO_BIN_EXE_Iksap"))
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}
