use std::fs;
use std::path::Path;

const BINDINGS: &str = "../src/bridge/bindings.ts";
const UPDATE: &str = "UPDATE_BINDINGS";

fn normalized(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// `UPDATE_BINDINGS=1 cargo test -p cucicode --test bindings` rewrites the file after a command or type changes.
#[test]
fn generated_bindings_match_the_commands() {
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join(BINDINGS);
    let fresh = std::env::temp_dir().join(format!("cucicode-bindings-{}.ts", std::process::id()));
    cucicode_lib::export_bindings(&fresh).unwrap();
    let generated = fs::read_to_string(&fresh).unwrap();
    fs::remove_file(&fresh).unwrap();
    if std::env::var_os(UPDATE).is_some() {
        fs::write(&committed, &generated).unwrap();
    }
    let current = fs::read_to_string(&committed).unwrap_or_default();
    assert!(normalized(&current) == normalized(&generated), "bindings.ts is out of date: run {UPDATE}=1 cargo test -p cucicode --test bindings");
}
