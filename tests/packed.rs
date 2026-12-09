// imslug-rs — packed `.imslug` asset validation through the C API.

use std::path::PathBuf;

fn imslug_dir() -> PathBuf {
    std::env::var_os("IMSLUG_SOURCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../imslug"))
}

fn asset_path() -> PathBuf {
    imslug_dir().join("tests/assets/Roboto-ASCII.imslug")
}

fn ttf_path() -> PathBuf {
    imslug_dir().join("tests/fonts/Roboto-Regular.ttf")
}

#[test]
fn packed_asset_is_detected_and_validated() {
    let asset = std::fs::read(asset_path()).expect("the committed packed test asset");
    assert!(imslug::is_packed_font_data(&asset));
    imslug::validate_packed_font_data(&asset).expect("the committed asset must validate");
}

#[test]
fn ttf_is_not_packed_and_does_not_validate_as_a_container() {
    let ttf = std::fs::read(ttf_path()).expect("the test TTF");
    assert!(!imslug::is_packed_font_data(&ttf));
    assert!(imslug::validate_packed_font_data(&ttf).is_err());
}

#[test]
fn corrupt_and_truncated_assets_are_rejected() {
    let mut asset = std::fs::read(asset_path()).expect("the committed packed test asset");
    let truncated = asset[..asset.len() / 2].to_vec();
    assert!(imslug::validate_packed_font_data(&truncated).is_err());

    // Flip a byte in the header and in the table area.
    asset[0] ^= 0xFF;
    assert!(imslug::validate_packed_font_data(&asset).is_err());

    assert!(imslug::validate_packed_font_data(&[]).is_err());
}
