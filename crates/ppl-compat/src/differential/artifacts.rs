//! Pictures of image mismatches: what each side showed, and where they
//! differ.
use super::*;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The PNG files written for one image mismatch.
#[derive(Debug, Clone, Serialize)]
pub struct ImageArtifacts {
    pub step: String,
    pub path: String,
    pub backend: BackendId,
    pub reference: Option<BackendId>,
    pub expected: PathBuf,
    pub actual: PathBuf,
    /// Absent when the two images differ in size.
    pub diff: Option<PathBuf>,
}

fn observed(runs: &[BackendRun], backend: BackendId, step: &str, path: &str) -> Option<Image> {
    let run = runs.iter().find(|r| r.backend == backend)?;
    let data = &run.observations.iter().find(|o| o.step == step)?.data;
    serde_json::from_value(data.pointer(path)?.clone()).ok()
}

fn slug(text: &str) -> String {
    let slug: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    slug.trim_matches('_').to_owned()
}

fn save(path: &Path, image: &Image) -> Result<(), String> {
    ppl_graphics::grob_from_pixels(image.width, image.height, &image.pixels)
        .save_png(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Saves `<name>.expected.png`, `<name>.actual.png` and `<name>.diff.png`
/// (the expected image dimmed, differing pixels magenta) in `dir` for every
/// image mismatch whose two images are both available.
pub fn write_image_artifacts(
    comparison: &Comparison,
    dir: &Path,
) -> Result<Vec<ImageArtifacts>, String> {
    let mut written = vec![];
    for m in comparison
        .mismatches
        .iter()
        .filter(|m| m.path.ends_with("/image"))
    {
        let actual = observed(&comparison.runs, m.backend, &m.step, &m.path);
        let expected = match m.reference {
            Some(reference) => observed(&comparison.runs, reference, &m.step, &m.path),
            // A declared expectation carries the expected image itself.
            None => m
                .expected
                .clone()
                .and_then(|value| serde_json::from_value(value).ok()),
        };
        let (Some(expected), Some(actual)) = (expected, actual) else {
            continue;
        };
        if compare_images(&expected, &actual, false).is_err() {
            continue;
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let backend = serde_json::to_value(m.backend)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let stem = dir.join(format!("{}-{}-{}", slug(&m.step), slug(&m.path), backend));
        let file = |kind: &str| stem.with_extension(format!("{kind}.png"));
        save(&file("expected"), &expected)?;
        save(&file("actual"), &actual)?;
        let diff = if expected.width == actual.width && expected.height == actual.height {
            let pixels = ppl_graphics::diff_pixels(
                &actual.pixels,
                &expected.pixels,
                None,
                ppl_graphics::PixelMatch::Exact,
            );
            let picture = Image {
                width: expected.width,
                height: expected.height,
                pixels,
            };
            save(&file("diff"), &picture)?;
            Some(file("diff"))
        } else {
            None
        };
        written.push(ImageArtifacts {
            step: m.step.clone(),
            path: m.path.clone(),
            backend: m.backend,
            reference: m.reference,
            expected: file("expected"),
            actual: file("actual"),
            diff,
        });
    }
    Ok(written)
}
