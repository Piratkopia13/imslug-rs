// imslug-rs — build script.
//
// Builds the imslug C++ library through its CMake project into
// `target/imslug-cmake` (dear-imgui), `target/imslug-cmake-bundled`, or
// `target/imslug-cmake-core` (override the source tree with IMSLUG_SOURCE_DIR,
// the build dir with IMSLUG_RS_BUILD_DIR). The source defaults to the sibling
// `../imslug` development checkout, then to the `imslug/` submodule that Cargo
// checks out for git dependencies.
//
// Two Dear ImGui ownership modes:
//   * `dear-imgui` (default): `dear-imgui-sys` owns the Dear ImGui headers and
//     symbols. imslug is compiled headers-only against that exact tree
//     (IMSLUG_IMGUI_HEADERS_ONLY=ON, IMSLUG_VULKAN_IMGUI_BACKEND=OFF) and every
//     DEP_DEAR_IMGUI_DEFINE_* define is forwarded, so one ImGui instance is
//     shared with no duplicate symbols.
//   * `bundled-imgui`: imslug's CMake project builds Dear ImGui itself (local
//     checkout or FetchContent) and the crate compiles its tiny context shim.
//     This keeps the dependency-free CPU smoke build working.
//
// `dear-imgui` and `bundled-imgui` are mutually exclusive (compile_error! in
// src/lib.rs); a build with neither only exposes the raw/core API.

use std::env;
use std::fs;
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

fn target_defines() -> Vec<String> {
    let mut defines: Vec<String> = env::vars()
        .filter_map(|(key, value)| {
            key.strip_prefix("DEP_DEAR_IMGUI_DEFINE_")
                .map(|name| format!("{name}={value}"))
        })
        .collect();
    defines.sort();
    defines
}

/// Writes the configure inputs and returns true when they changed (a
/// reconfigure is needed). CMake itself only re-runs when its project files
/// change, so a feature/define/path change must be detected here.
fn configure_inputs_changed(build_dir: &Path, inputs: &[String]) -> bool {
    let stamp = build_dir.join(".imslug-rs-config");
    fs::read_to_string(&stamp).ok().as_deref() != Some(inputs.join("\n").as_str())
}

fn write_configure_stamp(build_dir: &Path, inputs: &[String]) {
    fs::create_dir_all(build_dir).unwrap_or_else(|error| {
        panic!(
            "could not create the CMake build directory {}: {error}",
            build_dir.display()
        )
    });
    let stamp = build_dir.join(".imslug-rs-config");
    fs::write(&stamp, inputs.join("\n"))
        .unwrap_or_else(|error| panic!("could not write {}: {error}", stamp.display()));
}

fn rerun_if_changed_dir(dir: &Path) {
    if dir.is_dir() {
        println!("cargo:rerun-if-changed={}", dir.display());
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/imslug_rs_shim.cpp");
    println!("cargo:rerun-if-env-changed=IMSLUG_SOURCE_DIR");
    println!("cargo:rerun-if-env-changed=IMSLUG_RS_BUILD_DIR");
    println!("cargo:rerun-if-env-changed=IMSLUG_IMGUI_DIR");
    println!("cargo:rerun-if-env-changed=IMSLUG_CMAKE");
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");

    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let sibling_imslug = manifest_dir
        .parent()
        .expect("the crate lives in a directory")
        .join("imslug");
    let imslug_dir = env::var_os("IMSLUG_SOURCE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            [sibling_imslug.clone(), manifest_dir.join("imslug")]
                .into_iter()
                .find(|dir| dir.join("imslug_c.h").exists())
        })
        .unwrap_or(sibling_imslug);
    assert!(
        imslug_dir.join("imslug_c.h").exists(),
        "no imslug checkout at {} - set IMSLUG_SOURCE_DIR",
        imslug_dir.display()
    );

    // Watch the sources CMake compiles: the root files, the backend module and
    // the committed shader header.
    println!(
        "cargo:rerun-if-changed={}",
        imslug_dir.join("CMakeLists.txt").display()
    );
    for entry in fs::read_dir(&imslug_dir).expect("read the imslug source tree") {
        let path = entry.expect("read an imslug source entry").path();
        if path.is_file()
            && matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("h" | "hpp" | "cpp" | "c")
            )
        {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    rerun_if_changed_dir(&imslug_dir.join("backends"));
    rerun_if_changed_dir(&imslug_dir.join("shaders"));
    rerun_if_changed_dir(&imslug_dir.join("third_party/stb"));

    let dear_imgui = cfg!(feature = "dear-imgui");
    let bundled_imgui = cfg!(feature = "bundled-imgui");
    assert!(
        !(dear_imgui && bundled_imgui),
        "features `dear-imgui` and `bundled-imgui` are mutually exclusive"
    );

    // The Dear ImGui ownership modes use different headers/defines, so they
    // must never share CMake object files. The default (dear-imgui) keeps the
    // documented path; the other modes get their own build directory.
    let build_dir = env::var_os("IMSLUG_RS_BUILD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let suffix = if bundled_imgui {
                "-bundled"
            } else if dear_imgui {
                ""
            } else {
                "-core"
            };
            manifest_dir.join(format!("target/imslug-cmake{suffix}"))
        });
    let cmake = cmake_exe();

    let vulkan = cfg!(feature = "vulkan");
    let wchar32 = cfg!(feature = "wchar32");
    let static_crt = env::var("CARGO_CFG_TARGET_FEATURE")
        .unwrap_or_default()
        .split(',')
        .any(|feature| feature == "crt-static");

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
        .arg("-DIMSLUG_BUILD_TOOLS=OFF")
        .arg("-DIMSLUG_BACKEND_OPENGL3=OFF")
        .arg("-DIMSLUG_BACKEND_WEBGPU=OFF")
        .arg(format!(
            "-DIMSLUG_BACKEND_VULKAN={}",
            if vulkan { "ON" } else { "OFF" }
        ))
        .arg(format!(
            "-DIMSLUG_WCHAR32={}",
            if wchar32 { "ON" } else { "OFF" }
        ))
        .arg(format!(
            "-DIMSLUG_STATIC_CRT={}",
            if static_crt { "ON" } else { "OFF" }
        ));

    let mut inputs = vec![
        format!("imslug={}", imslug_dir.display()),
        format!("vulkan={vulkan}"),
        format!("wchar32={wchar32}"),
        format!("static_crt={static_crt}"),
        format!("dear_imgui={dear_imgui}"),
        format!("bundled_imgui={bundled_imgui}"),
    ];

    if dear_imgui {
        let include = env::var("DEP_DEAR_IMGUI_IMGUI_INCLUDE_PATH").unwrap_or_else(|_| {
            panic!(
                "dear-imgui-sys did not export DEP_DEAR_IMGUI_IMGUI_INCLUDE_PATH; \
                 make sure the `dear-imgui` feature is enabled"
            )
        });
        let defines = target_defines();
        configure
            .arg("-DIMSLUG_IMGUI_HEADERS_ONLY=ON")
            .arg("-DIMSLUG_VULKAN_IMGUI_BACKEND=OFF")
            .arg(format!("-DIMSLUG_IMGUI_DIR={include}"))
            .arg(format!(
                "-DIMSLUG_IMGUI_EXTRA_DEFINES={}",
                defines.join(";")
            ));
        inputs.push(format!("imgui_include={include}"));
        inputs.push(format!("imgui_defines={}", defines.join(";")));
        println!("cargo:rerun-if-env-changed=DEP_DEAR_IMGUI_IMGUI_INCLUDE_PATH");
        for (key, _) in env::vars() {
            if key.starts_with("DEP_DEAR_IMGUI_DEFINE_") {
                println!("cargo:rerun-if-env-changed={key}");
            }
        }
    } else if bundled_imgui {
        // This crate always drives the standalone Vulkan core (the ImGui
        // adapter's ImGui_ImplVulkan_* path is not used), so skip the adapter
        // even when the bundled build owns Dear ImGui.
        configure
            .arg("-DIMSLUG_IMGUI_HEADERS_ONLY=OFF")
            .arg("-DIMSLUG_VULKAN_IMGUI_BACKEND=OFF")
            .arg("-DIMSLUG_IMGUI_EXTRA_DEFINES=");
        if let Ok(imgui_dir) = env::var("IMSLUG_IMGUI_DIR") {
            configure.arg(format!("-DIMSLUG_IMGUI_DIR={imgui_dir}"));
            inputs.push(format!("imgui_dir={imgui_dir}"));
        } else {
            configure.arg("-DIMSLUG_IMGUI_DIR=");
        }
    } else {
        // Core-only build: no Dear ImGui source is provided by this crate.
        configure
            .arg("-DIMSLUG_IMGUI_HEADERS_ONLY=ON")
            .arg("-DIMSLUG_VULKAN_IMGUI_BACKEND=OFF");
        if let Ok(imgui_dir) = env::var("IMSLUG_IMGUI_DIR") {
            configure.arg(format!("-DIMSLUG_IMGUI_DIR={imgui_dir}"));
            inputs.push(format!("imgui_dir={imgui_dir}"));
        } else {
            panic!(
                "the `imslug` crate needs a Dear ImGui build: enable `dear-imgui` \
                 (or `bundled-imgui`), or set IMSLUG_IMGUI_DIR"
            );
        }
    }

    if !build_dir.join("CMakeCache.txt").exists() || configure_inputs_changed(&build_dir, &inputs) {
        run(&mut configure, "cmake configure (imslug)");
        write_configure_stamp(&build_dir, &inputs);
    }

    // Build exactly the libraries this crate links.
    let mut targets = vec!["imslug"];
    if vulkan {
        targets.push("imslug_vulkan");
    }
    for target in &targets {
        let mut build = Command::new(&cmake);
        build
            .arg("--build")
            .arg(&build_dir)
            .arg("--target")
            .arg(target)
            .arg("--config")
            .arg("Release");
        run(&mut build, &format!("cmake build ({target})"));
    }

    // Static link order: dependents first (imslug_vulkan -> imslug -> stb/imgui).
    let mut link_libraries = Vec::new();
    if vulkan {
        link_libraries.push("imslug_vulkan");
    }
    link_libraries.push("imslug");
    link_libraries.push("imslug_stb");
    if bundled_imgui {
        link_libraries.push("imslug_imgui");
    }
    for name in link_libraries {
        let dir = library_dir(&build_dir, name).unwrap_or_else(|| {
            panic!("CMake did not produce {name} under {}", build_dir.display())
        });
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static={name}");
    }

    if bundled_imgui {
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
    }

    // The Vulkan loader: CMake's Vulkan::Vulkan target is not visible to
    // rustc, so the import library must be named here (the C++ core calls the
    // global vk* entry points; ash loads the loader dynamically at runtime).
    if vulkan {
        match env::var("CARGO_CFG_TARGET_OS").as_deref() {
            Ok("windows") => {
                if let Ok(sdk) = env::var("VULKAN_SDK") {
                    println!("cargo:rustc-link-search=native={sdk}\\Lib");
                }
                println!("cargo:rustc-link-lib=dylib=vulkan-1");
            }
            Ok("macos") | Ok("ios") => println!("cargo:rustc-link-lib=dylib=vulkan"),
            _ => println!("cargo:rustc-link-lib=dylib=vulkan"),
        }
    }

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
