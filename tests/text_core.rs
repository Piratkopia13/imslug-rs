//! Non-ImGui core text API: no Dear ImGui context is created here.

use imslug::text;
use imslug::text::GlyphInstance;

fn imslug_repo() -> std::path::PathBuf {
    std::env::var_os("IMSLUG_SOURCE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../imslug"))
}

fn font_path() -> std::path::PathBuf {
    imslug_repo().join("tests/fonts/Roboto-Regular.ttf")
}

#[test]
fn core_font_metrics_and_instances_without_imgui() {
    assert!(!text::is_initialized());
    assert!(text::init(text::config_default()));
    assert!(text::is_initialized());
    assert!(!text::pools().is_null());

    let mut font = text::Font::from_file_ttf(font_path(), 0).expect("font");
    let metrics = font.metrics(18.0).expect("font metrics");
    assert!(metrics.UnitsPerEm > 0);
    assert!(metrics.PixelsPerEm > 0.0);
    assert!(metrics.Ascent > 0.0);

    let codepoint = u32::from('A');
    assert!(font.glyph_index(codepoint) > 0);
    let glyph = font.glyph_metrics(codepoint, 18.0).expect("glyph metrics");
    assert!(glyph.AdvanceX > 0.0);
    assert!(glyph.AdvanceEm > 0.0);

    let mut instances = [GlyphInstance::default(); 16];
    let written = font.build_instances(codepoint, 100.0, 200.0, 18.0, [1.0; 4], &mut instances);
    assert_eq!(written, 1);
    assert!(instances[0].ScreenMaxX > instances[0].ScreenMinX);
    assert!(instances[0].ScreenMaxY > instances[0].ScreenMinY);

    assert_eq!(
        font.build_instances(u32::from(' '), 0.0, 0.0, 18.0, [1.0; 4], &mut instances),
        0
    );

    drop(font);

    // Packed `.imslug` assets take the same path (auto-detected by content).
    let packed = imslug_repo().join("tests/assets/Roboto-ASCII.imslug");
    let mut packed_font = text::Font::from_file_ttf(&packed, 0).expect("packed font");
    assert_eq!(
        packed_font.build_instances(codepoint, 0.0, 0.0, 18.0, [1.0; 4], &mut instances),
        1
    );
    drop(packed_font);

    text::shutdown();
    assert!(!text::is_initialized());
}
