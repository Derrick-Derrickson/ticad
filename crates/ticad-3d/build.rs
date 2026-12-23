//! With the `occt` feature, compiles the C++ shim and links the system's OpenCASCADE
//! dynamically. `OCCT_INCLUDE_DIR` and `OCCT_LIB_DIR` override where it is looked for. Without
//! the feature this does nothing.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "occt")]
    occt();
}

#[cfg(feature = "occt")]
fn occt() {
    use std::path::PathBuf;

    println!("cargo:rerun-if-changed=src/occt_shim.cpp");
    println!("cargo:rerun-if-env-changed=OCCT_INCLUDE_DIR");
    println!("cargo:rerun-if-env-changed=OCCT_LIB_DIR");

    let include = PathBuf::from(
        std::env::var_os("OCCT_INCLUDE_DIR").unwrap_or_else(|| "/usr/include/opencascade".into()),
    );
    let version = std::fs::read_to_string(include.join("Standard_Version.hxx")).unwrap_or_else(|_| {
        panic!(
            "OpenCASCADE headers not found in {}: install them (Debian and Ubuntu: \
             libocct-data-exchange-dev) or set OCCT_INCLUDE_DIR and OCCT_LIB_DIR",
            include.display()
        )
    });
    let number = |name: &str| -> u32 {
        version
            .lines()
            .find_map(|line| {
                let mut words = line.split_whitespace();
                (words.next() == Some("#define") && words.next() == Some(name))
                    .then(|| words.next()?.parse().ok())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("{name} is missing from Standard_Version.hxx"))
    };
    let release = (number("OCC_VERSION_MAJOR"), number("OCC_VERSION_MINOR"));

    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("src/occt_shim.cpp")
        // As system headers, so that the kernel's own warnings stay out of the build.
        .flag("-isystem")
        .flag(include.to_str().expect("OCCT_INCLUDE_DIR is not UTF-8"))
        .compile("ticad_occt_shim");

    if let Some(dir) = std::env::var_os("OCCT_LIB_DIR") {
        println!("cargo:rustc-link-search=native={}", PathBuf::from(dir).display());
    }
    // OpenCASCADE 7.8 merged the exchange toolkits.
    let exchange: &[&str] = if release >= (7, 8) {
        &["TKDESTEP", "TKDEIGES"]
    } else {
        &["TKIGES", "TKSTEP", "TKSTEP209", "TKSTEPAttr", "TKSTEPBase"]
    };
    let common = [
        "TKXSBase", "TKBO", "TKBool", "TKPrim", "TKMesh", "TKShHealing", "TKTopAlgo",
        "TKGeomAlgo", "TKBRep", "TKGeomBase", "TKG3d", "TKG2d", "TKMath", "TKernel",
    ];
    for library in exchange.iter().chain(&common) {
        println!("cargo:rustc-link-lib=dylib={library}");
    }
}
