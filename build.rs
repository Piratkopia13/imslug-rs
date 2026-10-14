// imslug-rs — build script.
//
// Builds the imslug C++ library through CMake into `target/imslug-cmake`
// (override the source tree with IMSLUG_SOURCE_DIR, the build dir with
// IMSLUG_RS_BUILD_DIR), compiles the small C++ shim that owns the Dear ImGui
// context, and emits the link flags for the Rust crate.
//
// The crate deliberately builds its own Dear ImGui (through imslug's CMake
// project). Mixing this crate with imgui-sys in one binary is not supported
// yet: two Dear ImGui builds mean duplicate symbols and incompatible pointers
// (see docs/BINDINGS.md in the imslug repo, D26).

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(command: &mut Command, what: &str) {
    let status = command
        .status()
        .unwrap_or_else(|error| panic!("failed to run {what}: {error}"));
    if !status.success() {
        panic!("{what} failed with {status}");
    }
}

/// Directory holding `name.lib`/`libname.a` for the generator in use
/// (single-config: the build dir; multi-config: `<build>/<config>`).
fn library_dir(build_dir: &Path, name: &str) -> Option<PathBuf> {
    let candidates = [
        build_dir.to_path_buf(),
        build_dir.join("Release"),
        build_dir.join("Debug"),
        build_dir.join("RelWithDebInfo"),
    ];
    for dir in candidates {
        for file in [format!("{name}.lib"), format!("lib{name}.a")] {
            if dir.join(file).exists() {
                return Some(dir);
            }
        }
    }
    None
}

/// Resolves the cmake executable: `IMSLUG_CMAKE`, then PATH, then the CMake
/// bundled with Visual Studio (the same fallback scripts/build.bat uses).
fn cmake_exe() -> String {
    if let Ok(explicit) = env::var("IMSLUG_CMAKE") {
        return explicit;
    }
    if Command::new("cmake").arg("--version").output().is_ok() {
        return "cmake".to_string();
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let vswhere = PathBuf::from(
            env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into()),
        )
        .join(r"Microsoft Visual Studio\Installer\vswhere.exe");
        if let Ok(output) = Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ])
            .output()
        {
            if output.status.success() {
                let install = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !install.is_empty() {
                    let candidate = PathBuf::from(install)
                        .join(r"Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe");
                    if candidate.exists() {
                        return candidate.to_string_lossy().into_owned();
                    }
                }
            }
        }
    }
    "cmake".to_string() // let the run fail with the standard "not found"
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/imslug_rs_shim.cpp");
    println!("cargo:rerun-if-env-changed=IMSLUG_SOURCE_DIR");
    println!("cargo:rerun-if-env-changed=IMSLUG_RS_BUILD_DIR");
    println!("cargo:rerun-if-env-changed=IMSLUG_IMGUI_DIR");
    println!("cargo:rerun-if-env-changed=IMSLUG_CMAKE");

    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let imslug_dir = env::var_os("IMSLUG_SOURCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            manifest_dir
                .parent()
                .expect("the crate lives in a directory")
                .join("imslug")
        });
    assert!(
        imslug_dir.join("imslug_c.h").exists(),
        "no imslug checkout at {} - set IMSLUG_SOURCE_DIR",
        imslug_dir.display()
    );

    let build_dir = env::var_os("IMSLUG_RS_BUILD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("target/imslug-cmake"));
    let cmake = cmake_exe();

    // Configure once; CMake re-runs itself when the project files change.
    if !build_dir.join("CMakeCache.txt").exists() {
        let mut configure = Command::new(&cmake);
        configure
            .arg("-S")
            .arg(&imslug_dir)
            .arg("-B")
            .arg(&build_dir)
            .arg("-DCMAKE_BUILD_TYPE=Release")
            .arg("-DIMSLUG_BUILD_TESTS=OFF")
            .arg("-DIMSLUG_BUILD_EXAMPLES=OFF")
            .arg("-DIMSLUG_BUILD_C_EXAMPLE=OFF")
            .arg("-DIMSLUG_BUILD_TOOLS=OFF");
        if let Ok(imgui_dir) = env::var("IMSLUG_IMGUI_DIR") {
            configure.arg(format!("-DIMSLUG_IMGUI_DIR={imgui_dir}"));
        }
        run(&mut configure, "cmake configure (imslug)");
    }

    // `imslug` pulls in imslug_stb + imslug_imgui; build that target only.
    let mut build = Command::new(&cmake);
    build
        .arg("--build")
        .arg(&build_dir)
        .arg("--target")
        .arg("imslug")
        .arg("--config")
        .arg("Release");
    run(&mut build, "cmake build (imslug)");

    for name in ["imslug", "imslug_stb", "imslug_imgui"] {
        let dir = library_dir(&build_dir, name).unwrap_or_else(|| {
            panic!("CMake did not produce {name} under {}", build_dir.display())
        });
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static={name}");
    }
    // Optional: link the Vulkan module when the checkout has a Vulkan SDK.
    // Unreferenced static objects are not pulled, so this is inert until a
    // binding actually calls an imslug_vulkan symbol.
    if let Some(dir) = library_dir(&build_dir, "imslug_vulkan") {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=imslug_vulkan");
    }

    // Dear ImGui headers for the shim: an explicit checkout, or the
    // FetchContent tree the CMake configure produced.
    let imgui_dir = env::var_os("IMSLUG_IMGUI_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let fetched = build_dir.join("_deps/imgui-src");
            fetched.join("imgui.h").exists().then_some(fetched)
        })
        .unwrap_or_else(|| {
            panic!(
                "could not locate Dear ImGui headers - set IMSLUG_IMGUI_DIR, or let CMake fetch \
                 them (they should land in {}/_deps/imgui-src)",
                build_dir.display()
            )
        });

    let mut shim = cc::Build::new();
    shim.cpp(true)
        .std("c++17")
        .file(manifest_dir.join("src/imslug_rs_shim.cpp"))
        .include(&imslug_dir)
        .include(&imgui_dir)
        .warnings(false);
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        shim.flag_if_supported("-fno-exceptions");
    }
    shim.compile("imslug_rs_shim");

    // C++ runtime for the static libraries (the cc crate links libstdc++ for
    // its own objects; make the dependency explicit for the CMake ones too).
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux") | Ok("android") => {
            println!("cargo:rustc-link-lib=dylib=stdc++");
            println!("cargo:rustc-link-lib=dylib=m");
        }
        Ok("macos") | Ok("ios") => {
            println!("cargo:rustc-link-lib=dylib=c++");
        }
        _ => {}
    }
}
