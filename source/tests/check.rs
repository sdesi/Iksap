use std::process::Command;

const PDF: &str = "tests/print.pdf";

#[test]
fn print_geometry_and_embedded_profile() {
    let report = iksap::inspect(PDF).unwrap();
    assert_eq!(report.profiles, ["sRGB built-in (Custom)"]);
    assert_eq!(report.pages.len(), 2);
    let page = &report.pages[0];
    assert_eq!(page.size_source, "TrimBox");
    assert_eq!(page.size_mm.map(f64::round), [90., 50.]);
    for edge in page.bleed_mm.unwrap() {
        assert!((edge - 3.).abs() < 0.001);
    }
}

#[test]
fn same_image_in_a_form_at_two_scales() {
    let report = iksap::inspect(PDF).unwrap();
    let art = report.pages[0].artwork.as_ref().unwrap();
    assert_eq!(art.ppi, Some((150., 300.)));
    assert_eq!(art.images, 2);
    assert!(art.live_text);
    assert!(art.checks.colors.contains("RGB"));
    assert!(art.checks.missing_fonts.contains("Helvetica"));
}

#[test]
fn rotated_page_with_unused_font_and_no_trim() {
    let report = iksap::inspect(PDF).unwrap();
    let page = &report.pages[1];
    assert_eq!(page.size_source, "MediaBox");
    assert_eq!(page.size_mm.map(f64::round), [70., 110.]);
    assert!(page.bleed_mm.is_none());
    let art = page.artwork.as_ref().unwrap();
    assert!(!art.live_text);
    assert!(art.ppi.is_none());
    assert!(art.checks.missing_fonts.is_empty());
    assert!(!art.checks.colors.contains("RGB"));
}

#[test]
fn bad_input_does_not_stop_the_batch() {
    let out =
        Command::new(env!("CARGO_BIN_EXE_iksap-cli")).args(["Cargo.toml", PDF]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("150–300 PPI"));
}
