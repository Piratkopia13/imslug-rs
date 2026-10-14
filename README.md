# imslug-rs

Rust wrapper for **imslug** — Slug-based GPU text rendering for Dear ImGui
(local sibling checkout: `../imslug`).

Status (M6): core API + smoke scope. The crate links the imslug C library
(built through its CMake project), exposes a safe wrapper around the core
functions (`init`, `add_font_from_file_ttf`, `shutdown`, statistics, version)
and creates/destroys the Dear ImGui context through a small C++ shim. Full
rendering — in particular the `imgui-rs-vulkan-renderer` integration — is
deferred; see `docs/BINDINGS.md` in the imslug repository for the requirements
and PLAN §11 D26.

## Build and test

```sh
cargo test        # builds imslug via CMake, links, runs tests/smoke.rs
cargo build
```

Overrides (environment):

| Variable | Meaning |
|---|---|
| `IMSLUG_SOURCE_DIR` | imslug checkout to build (default `../imslug`). |
| `IMSLUG_RS_BUILD_DIR` | CMake build dir (default `target/imslug-cmake`). |
| `IMSLUG_IMGUI_DIR` | Dear ImGui checkout to build against (default: CMake fetches the pinned tag). |
| `IMSLUG_CMAKE` | `cmake` executable to use. |
| `IMSLUG_RS_FONT` | font used by the smoke test (default `../imslug/tests/fonts/Roboto-Regular.ttf`). |

The crate deliberately builds its own Dear ImGui: mixing it with `imgui-sys`
in one binary is not supported yet (duplicate symbols / incompatible
pointers), which is part of the deferred renderer integration.

## Layout

* `src/sys.rs` — hand-written `extern "C"` declarations mirroring `imslug_c.h`.
* `src/lib.rs` — safe wrapper (`Config`, `Font`, `context`, …).
* `src/imslug_rs_shim.cpp` — the only C++ in the crate: Dear ImGui context.
* `build.rs` — CMake + shim build and link flags.
* `tests/smoke.rs` — link, context, font, statistics, clean shutdown.

## License

MIT (same as imslug).
