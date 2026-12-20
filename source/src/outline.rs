use crate::{Result, inspect_document, trim::write_new};
use lopdf::Document;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

fn program() -> Result<PathBuf> {
    let exe =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Missing application data folder")?)
            .join("Iksap/Ghostscript/10.08.1/gswin64c.exe");
    if !exe.is_file() {
        return Err("Ghostscript module missing · see tools/Install-Outlines.ps1".into());
    }
    Ok(exe)
}

pub fn outline_copy(input: &Path, output: &Path) -> Result<()> {
    let input = std::path::absolute(input)?;
    let mut original = Document::load(&input)?;
    let before = inspect_document(&original)?;
    if !before
        .pages
        .iter()
        .any(|p| p.artwork.as_ref().is_ok_and(|a| a.live_text))
    {
        return Err("No live text found".into());
    }
    let exe = program()?;
    let mut cmd = Command::new(&exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // Do not hand the destination name to Ghostscript. Only publish validated output.
    let run = cmd
        .current_dir(exe.parent().unwrap())
        .args([
            "-q",
            "-dSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-dPDFSTOPONERROR",
            "-sDEVICE=pdfwrite",
            "-dNoOutputFonts",
            "-dAutoRotatePages=/None",
            "-sColorConversionStrategy=LeaveColorUnchanged",
            "-dDownsampleColorImages=false",
            "-dDownsampleGrayImages=false",
            "-dDownsampleMonoImages=false",
            "-dAutoFilterColorImages=false",
            "-dAutoFilterGrayImages=false",
            "-dColorImageFilter=/FlateEncode",
            "-dGrayImageFilter=/FlateEncode",
            "-sOutputFile=%stdout",
            "-f",
        ])
        .arg(&input)
        .output()?;
    if !run.status.success() {
        return Err(format!(
            "Outline failed · {}",
            String::from_utf8_lossy(&run.stderr)
                .lines()
                .next()
                .unwrap_or("PDF conversion error")
        )
        .into());
    }
    let mut doc = Document::load_mem(&run.stdout)?;
    drop(run);
    // pdfwrite can discard OutputIntents. Keep the entire referenced ICC graph.
    if original.catalog()?.has(b"OutputIntents") {
        original.renumber_objects_with(
            doc.max_id
                .checked_add(1)
                .ok_or("Invalid PDF object count")?,
        );
        let intents = original.catalog()?.get(b"OutputIntents")?.clone();
        doc.catalog_mut()?.set("OutputIntents", intents);
        doc.objects.extend(original.objects);
        doc.prune_objects();
        doc.renumber_objects();
    }
    let after = inspect_document(&doc)?;
    if before.pages.len() != after.pages.len() || before.profiles != after.profiles {
        return Err("Page count or output profile changed".into());
    }
    for (a, b) in before.pages.iter().zip(&after.pages) {
        if !b.artwork.as_ref().is_ok_and(|art| !art.live_text) {
            return Err("Could not verify text outlines".into());
        }
        let changed = |(x, y): (f64, f64)| (x - y).abs() > 0.02;
        if a.size_source != b.size_source
            || a.size_mm.into_iter().zip(b.size_mm).any(changed)
            || match (a.bleed_mm, b.bleed_mm) {
                (Some(x), Some(y)) => x.into_iter().zip(y).any(changed),
                (None, None) => false,
                _ => true,
            }
        {
            return Err("Page size or bleed changed".into());
        }
    }
    write_new(&mut doc, output)
}

#[test]
fn outline_preserves_pages_and_profile() {
    if program().is_err() && std::env::var_os("IKSAP_TEST_OUTLINE").is_none() {
        return;
    }
    let target = std::env::temp_dir().join(format!("Тест {}_curv.pdf", std::process::id()));
    outline_copy(Path::new("tests/print.pdf"), &target).unwrap();
    let r = crate::inspect(&target).unwrap();
    assert_eq!(r.pages.len(), 2);
    assert_eq!(r.profiles, ["sRGB built-in (Custom)"]);
    assert!(
        r.pages
            .iter()
            .all(|p| !p.artwork.as_ref().unwrap().live_text)
    );
    assert!(r.pages[0].artwork.as_ref().unwrap().checks.painted);
    std::fs::remove_file(target).unwrap();
}
