//! Embeds the Windows resources (the app icon) into the executable; other systems skip it.

const RESOURCE_SCRIPT: &str = "resources/native.rc";

fn main() -> Result<(), embed_resource::CompilationResult> {
    embed_resource::compile(RESOURCE_SCRIPT, embed_resource::NONE).manifest_required()
}
