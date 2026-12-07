fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let third_party_softcam = std::path::Path::new(&manifest_dir)
        .parent()
        .unwrap()
        .join("third_party")
        .join("softcam");
    if third_party_softcam.is_dir() {
        println!("cargo:rustc-link-search=native={}", third_party_softcam.display());
    }
    println!("cargo:rustc-link-search=native={}", manifest_dir);
    println!("cargo:rustc-link-lib=softcam");
}
