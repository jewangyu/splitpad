fn main() {
    // Manifest: modern common controls (v6) and per-monitor DPI awareness.
    println!("cargo:rerun-if-changed=res/splitpad.rc");
    println!("cargo:rerun-if-changed=res/splitpad.manifest");
    embed_resource::compile("res/splitpad.rc", embed_resource::NONE).manifest_required().unwrap();
}
