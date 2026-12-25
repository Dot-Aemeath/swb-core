fn main() {
    println!("cargo:rerun-if-env-changed=SWB_BLOOD_BUILD");
    let out = std::path::Path::new("../out").join(std::env::var("SWB_BLOOD_BUILD").unwrap_or_default());
    let dir = out.canonicalize().unwrap();
    println!("cargo:rustc-link-search=native={}", dir.display());
    let header = std::fs::read_to_string(dir.join("swb.h")).unwrap();
    let size = header.split_once("sizeof(swb_Lane) == ").unwrap().1.split(',').next().unwrap();
    assert!(header.contains("alignof(swb_Lane) == 8,"));
    println!("cargo:rustc-env=LANE_BYTES={}", size.parse::<usize>().unwrap());
    println!("cargo:rustc-link-lib=dylib=swb");
    // Relative, so a target directory shared by two checkouts sees both headers.
    println!("cargo:rerun-if-changed={}/swb.h", out.display());
}
