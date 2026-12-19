use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=assistant.ico");
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let rc = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("assistant.rc");
        fs::write(&rc, "1 ICON \"assistant.ico\"\n").unwrap();
        embed_resource::compile_for_everything(rc, embed_resource::NONE)
            .manifest_required()
            .expect("Impossible d’intégrer l’icône Windows");
    }
}
