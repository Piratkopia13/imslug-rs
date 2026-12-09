// imslug-rs — the C++ shim.
//
// Dear ImGui is C++; this translation unit is the only C++ the crate compiles
// besides the imslug library itself. It exposes the context lifetime the Rust
// wrapper needs (the rest of the crate talks to imslug through imslug_c.h).

#include "imgui.h"

extern "C" int imslug_rs_create_context(void) {
  if (ImGui::GetCurrentContext() != nullptr)
    return 0;
  IMGUI_CHECKVERSION();
  ImGui::CreateContext();
  return 1;
}

extern "C" void imslug_rs_destroy_context(void) {
  if (ImGui::GetCurrentContext() != nullptr)
    ImGui::DestroyContext();
}

// ImGui-owned font memory: the atlas frees AddFontFromMemoryTTF data with the
// same allocator, so a safe wrapper must not hand it Rust-owned bytes.
extern "C" void *imslug_rs_imgui_alloc(size_t size) {
  return ImGui::MemAlloc(size);
}

extern "C" void imslug_rs_imgui_free(void *ptr) { ImGui::MemFree(ptr); }
