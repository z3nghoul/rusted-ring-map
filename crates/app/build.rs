//! Embeds the icon in the exe. Id 1 is required: the window and Explorer both look it up by it.
//! `assets/icon.ico` is built from `assets/icon.svg`.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    embed_resource::compile("icon.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed the icon");
}
