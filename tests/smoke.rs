// imslug-rs — bundled-build smoke test.
//
// Links the crate, creates a Dear ImGui context (through the crate's shim),
// initializes imslug, adds a font from the imslug test fonts, checks
// registration + statistics and shuts down cleanly. Runs with
// `--no-default-features --features bundled-imgui,wchar32`; the default
// (dear-imgui) build owns the context through dear-imgui-rs instead.

#![cfg(feature = "bundled-imgui")]

use std::path::PathBuf;

fn font_path() -> PathBuf {
    if let Ok(path) = std::env::var("IMSLUG_RS_FONT") {
        return PathBuf::from(path);
    }
    let imslug_dir = std::env::var_os("IMSLUG_SOURCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../imslug"));
    imslug_dir.join("tests/fonts/Roboto-Regular.ttf")
}

#[test]
fn smoke_link_context_font_shutdown() {
    println!(
        "imslug version: {} (num {})",
        imslug::version_string(),
        imslug::version_num()
    );
    assert!(!imslug::version_string().is_empty());

    assert!(imslug::context::create(), "creating the Dear ImGui context");

    // The documented default configuration.
    let config = imslug::config_default();
    assert_eq!(config.EnableSlugForRegisteredFonts, 1);
    assert_eq!(config.DebugDrawBounds, 0);
    assert_eq!(config.EnableFineClipReconstruction, 1);
    assert_eq!(config.MaxInstancesPerFrame, 0);
    assert_eq!(config.MaxGlyphSlabs, 0);
    assert_eq!(config.EnableColorFonts, 1);

    assert!(imslug::init(config), "imslug_init");

    let path = font_path();
    let font = imslug::add_font_from_file_ttf(&path, 18.0)
        .unwrap_or_else(|| panic!("adding the font {}", path.display()));
    assert!(
        imslug::is_registered(font),
        "the font must be Slug-registered"
    );

    // The memory path copies the bytes into ImGui-owned memory (the atlas
    // frees them with its own allocator when the context is destroyed).
    let bytes = std::fs::read(&path).expect("reading the test font");
    let memory_font =
        imslug::add_font_from_memory_ttf(&bytes, 18.0).expect("adding the font from memory");
    assert!(
        imslug::is_registered(memory_font),
        "the in-memory font must be Slug-registered"
    );
    assert!(
        imslug::add_font_from_memory_ttf(&bytes[..100], 18.0).is_none(),
        "too-short font data must be rejected before ImGui asserts"
    );

    let stats = imslug::get_statistics();
    println!("statistics: {stats:?}");
    assert_eq!(stats.DroppedRuns, 0);
    assert_eq!(stats.BoundsMismatches, 0);

    imslug::new_frame();
    imslug::shutdown();

    imslug::context::destroy();
    println!("imslug-rs smoke: OK");
}
