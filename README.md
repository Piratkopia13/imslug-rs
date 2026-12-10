# imslug-rs

Rust wrapper for **imslug** — Slug-based GPU text rendering for Dear ImGui
(local sibling checkout `../imslug`, or the `imslug/` submodule in git
checkouts).

Status: core API, standalone Vulkan backend, a **non-ImGui text API**
(`imslug::text`) and a `dear-imgui-rs` 0.23 + `dear-imgui-ash` 0.23 bridge,
covered by a headless visual-parity suite. The crate links the imslug C library
(built through its CMake project) against the Dear ImGui build owned by
`dear-imgui-sys`, so the whole binary shares one ImGui instance and one set of
symbols. The adapter selects the Dear ImGui 1.92 or 1.93 `ImFontLoader` shape at
compile time, so the standalone 1.92.9b build keeps working.

## Features

| Feature | Default | What it does |
|---|---|---|
| `vulkan` | yes | Standalone Vulkan backend (`imslug::vulkan`) and its C entry points. |
| `dear-imgui` | yes | Link against the Dear ImGui built by `dear-imgui-sys` (shared headers/symbols). Implies `wchar32`. |
| `dear-imgui-ash` | no | Safe `dear-imgui-rs` + `dear-imgui-ash` bridge: font registration, per-frame prepare/upload/draw. |
| `bundled-imgui` | no | imslug's CMake project builds Dear ImGui itself; exposes `context`. Mutually exclusive with `dear-imgui`. |
| `wchar32` | via `dear-imgui` | 32-bit `imslug_wchar` / `IMGUI_USE_WCHAR32`. |

## Using it with `dear-imgui-rs` + `dear-imgui-ash`

```rust
use dear_imgui_rs::{Context, FontId};
use imslug::dear_imgui_ash::{add_font_from_file_ttf, SlugAshBridge};
use imslug::vulkan::VulkanInitInfo;

let mut ctx = Context::create();
// Create the AshRenderer first: it publishes RendererHasTextures and the
// reset-render-state callback imslug needs.
let mut renderer = /* AshRenderer::with_default_allocator(...) */;
assert!(imslug::init(imslug::config_default()));
let mut bridge = SlugAshBridge::new(&VulkanInitInfo { /* Vulkan handles */ }).expect("bridge");
let font: FontId = add_font_from_file_ttf(&ctx, "fonts/Inter.ttf", 18.0).unwrap();

// Per frame:
let pending = ctx
    .begin_frame()
    .render(renderer.renderer_consumer().expect("renderer consumer"));
let (frame, retired, prepared) = bridge
    .prepare_and_upload(cmd, pending, &mut renderer)
    .expect("prepare/upload");
// Inside the render pass:
bridge
    .cmd_draw(cmd, &mut renderer, frame, prepared)
    .expect("draw");
// Complete `retired` after the GPU finished the batch.
```

`SlugAshBridge::prepare_and_upload` runs `AshRenderer::prepare_frame`, the
imslug pool upload and the draw-data pre-pass; `cmd_draw` wraps
`AshRenderer::cmd_draw` in the `RenderIO` frame scope so the Slug callbacks
record their instanced draws. The application still owns the device, render
pass / dynamic-rendering scope, command buffers, fences and viewport.

## Non-ImGui text (`imslug::text`)

The core API needs no `Context`, `ImFont` or `ImDrawData`, and shares the same
font parser, glyph records, pools and frozen instance layout:

```rust
use imslug::text;

assert!(text::init(text::config_default()));
let mut font = text::Font::from_file_ttf("fonts/Inter.ttf", 0).expect("font");
let metrics = font.metrics(18.0).expect("metrics");
let mut instances = [text::GlyphInstance::default(); 16];
let count = font.build_instances(
    'A' as u32,
    pen_x,
    pen_y,
    18.0,
    [1.0; 4],
    &mut instances,
);
// Reserve `count` records through imslug_vulkan_reserve_instances (or the
// OpenGL equivalent), copy them, then draw with the standalone backend.
```

`text::init` is idempotent (the first configuration wins) and shares one core
state with `imslug::init`, so an engine can use both paths; a repeated
`imslug::init` keeps its historical reinitialize behavior. Core fonts are
standalone: dropping `Font` destroys them and they are not owned by the ImGui
atlas. Placement is an axis-aligned scale+translate, matching the Slug shader;
color glyphs emit one instance per layer.

## Build and test

```sh
cargo test                                                   # default features
cargo test --no-default-features --features bundled-imgui,wchar32
cargo test --features dear-imgui-ash                         # includes the Vulkan suite
cargo test --test text_core                                  # non-ImGui core text, no GPU
IMSLUG_REQUIRE_VULKAN=1 cargo test --features dear-imgui-ash --test vulkan_render
```

The Vulkan suite renders the same scene with a Slug font and with the stock
atlas font on a headless device and applies imslug's golden budgets (1 px ink
mask, mean/edge/structural diff limits, zero validation errors) for the
render-pass and dynamic-rendering paths at 1x/2x/3x framebuffer scales. Without
a usable device it prints `[skip]` and passes; `IMSLUG_REQUIRE_VULKAN=1` turns
that into a failure.

Overrides (environment):

| Variable | Meaning |
|---|---|
| `IMSLUG_SOURCE_DIR` | imslug checkout to build (default: sibling `../imslug`, else the vendored `imslug/` submodule). |
| `IMSLUG_RS_BUILD_DIR` | CMake build dir (default `target/imslug-cmake` for `dear-imgui`, `...-bundled` / `...-core` for the other modes). |
| `IMSLUG_IMGUI_DIR` | `bundled-imgui` Dear ImGui checkout (default: CMake fetches the pinned tag). |
| `IMSLUG_CMAKE` | `cmake` executable to use. |
| `IMSLUG_RS_FONT` | font used by the bundled smoke test (default `../imslug/tests/fonts/Roboto-Regular.ttf`). |
| `VULKAN_SDK` | Vulkan SDK root (Windows link path for `vulkan-1.lib`). |

## Layout

* `src/sys.rs` — hand-written `extern "C"` declarations mirroring `imslug_c.h`
  plus ABI layout tests.
* `src/lib.rs` — ImGui-facing core wrapper (`Config`, `Font`, packed-asset
  validation, stats, version, the font-loader handle).
* `src/text.rs` — safe non-ImGui core text API (`text::Font`, metrics and
  glyph-instance emission).
* `src/vulkan.rs` — standalone Vulkan lifetime, frame scope and `RenderIO`
  trampolines.
* `src/dear_imgui_ash.rs` — `dear-imgui-rs` font registration and the
  `SlugAshBridge` frame sequence.
* `src/imslug_rs_shim.cpp` — the only C++ in the crate (bundled context only).
* `build.rs` — CMake configure/build, define/CRT alignment, link flags.
* `tests/vulkan_render.rs` — headless visual parity, packed asset, mixed
  fallback, overflow and overlay.
* `tests/text_core.rs` — non-ImGui core text; `tests/packed.rs` — `.imslug`
  validation; `tests/smoke.rs` — bundled CPU smoke.

## License

MIT (same as imslug).
