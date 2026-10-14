// imslug-rs — smoke test (M6 scope).
//
// Links the crate, creates a Dear ImGui context, initializes imslug, adds a
// font from the imslug test fonts, checks registration + statistics and shuts
// down cleanly. Rendering is intentionally out of scope (see the crate docs
// and docs/BINDINGS.md in the imslug repo).

use std::path::PathBuf;

fn font_path() -> PathBuf {
    if let Ok(path) = std::env::var("IMSLUG_RS_FONT") {
        return PathBuf::from(path);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../imslug/tests/fonts/Roboto-Regular.ttf")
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

    let stats = imslug::get_statistics();
    println!("statistics: {stats:?}");
    assert_eq!(stats.DroppedRuns, 0);
    assert_eq!(stats.BoundsMismatches, 0);

    imslug::new_frame();
    imslug::shutdown();

    imslug::context::destroy();
    println!("imslug-rs smoke: OK");
}
