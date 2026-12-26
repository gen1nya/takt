fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=data/takt.ico");
        println!("cargo:rerun-if-changed=data/takt.rc");
        embed_resource::compile("data/takt.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
