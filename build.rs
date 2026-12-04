use std::{env, path::PathBuf, process::Command};

fn main() {
    let mut build = cc::Build::new();
    for package in [
        "sdl3",
        "glib-2.0",
        "wayland-client",
        "pangocairo",
        "pangoft2",
        "fontconfig",
        "pixman-1",
    ] {
        let library =
            pkg_config::probe_library(package).unwrap_or_else(|e| panic!("{package}: {e}"));
        for path in library.include_paths {
            build.include(path);
        }
    }
    // The public fcft header uses Pixman, Fontconfig and FreeType. Some
    // distributions omit the private tllist.pc used only by fcft itself.
    build.include(pkg_config::get_variable("fcft", "includedir").expect("fcft headers"));
    println!(
        "cargo:rustc-link-search=native={}",
        pkg_config::get_variable("fcft", "libdir").expect("fcft library")
    );
    println!("cargo:rustc-link-lib=fcft");
    let protocols =
        pkg_config::get_variable("wayland-protocols", "pkgdatadir").expect("wayland-protocols");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, path) in [
        (
            "presentation",
            "stable/presentation-time/presentation-time.xml",
        ),
        (
            "background-effect",
            "staging/ext-background-effect/ext-background-effect-v1.xml",
        ),
    ] {
        let xml = PathBuf::from(&protocols).join(path);
        for (mode, ext) in [("client-header", "h"), ("private-code", "c")] {
            assert!(
                Command::new("wayland-scanner")
                    .arg(mode)
                    .arg(&xml)
                    .arg(out.join(format!("{name}.{ext}")))
                    .status()
                    .unwrap()
                    .success()
            );
        }
        build.file(out.join(format!("{name}.c")));
    }
    build
        .include(&out)
        .file("src/platform.c")
        .file("src/drop.c")
        .file("src/gpu/text.c")
        .compile("mt_linux_native");
    println!("cargo:rerun-if-changed=src/platform.c");
    println!("cargo:rerun-if-changed=src/drop.c");
    println!("cargo:rerun-if-changed=src/drop.h");
    println!("cargo:rerun-if-changed=src/gpu/text.c");
}
