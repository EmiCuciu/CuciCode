//! The models CuciCode can start chats and pipelines with, grouped by who serves them, for the settings pickers:
//! Claude Code's aliases, the free OpenCode models the last OpenCode session listed, and the NVIDIA NIM models.

use cucicode_core::settings::cucicode::{ModelEntry, ModelGroup, ModelPick, OpenCodeModel};

use crate::opencode::{is_nim_model, nim_model_value, NIM_MODELS, PROVIDER as OPENCODE};

/// The provider name of Claude Code.
pub const CLAUDE_PROVIDER: &str = "claude";
const CLAUDE_MODELS: [(&str, &str); 5] = [("default", "Default"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku"), ("opusplan", "Opus in plan mode, Sonnet otherwise")];
const CLAUDE_GROUP: &str = "Claude";
const OPENCODE_GROUP: &str = "OpenCode · free";
const NIM_GROUP: &str = "NVIDIA NIM";

fn entry(group: &str, provider: &str, model: &str, name: &str) -> ModelEntry {
    let pick = ModelPick { provider: provider.to_owned(), model: Some(model.to_owned()) };
    ModelEntry { key: pick.key(), pick, name: format!("{group} · {name}") }
}

/// Every model a picker offers, Claude first; the free OpenCode group is empty until an OpenCode session has listed
/// its models, and NVIDIA NIM's need the NIM key to work.
pub fn model_groups(opencode: &[OpenCodeModel]) -> Vec<ModelGroup> {
    let claude = CLAUDE_MODELS.iter().map(|(alias, name)| entry(CLAUDE_GROUP, CLAUDE_PROVIDER, alias, name)).collect();
    let free = opencode.iter().filter(|model| !is_nim_model(&model.value)).map(|model| entry(OPENCODE_GROUP, OPENCODE, &model.value, &model.name)).collect();
    let nim = NIM_MODELS.iter().map(|(id, name)| entry(NIM_GROUP, OPENCODE, &nim_model_value(id), name)).collect();
    vec![ModelGroup { label: CLAUDE_GROUP.to_owned(), models: claude }, ModelGroup { label: OPENCODE_GROUP.to_owned(), models: free }, ModelGroup { label: NIM_GROUP.to_owned(), models: nim }]
}

/// Every model of `groups`, in order, as one list for a picker.
pub fn model_entries(groups: &[ModelGroup]) -> Vec<ModelEntry> {
    groups.iter().flat_map(|group| group.models.iter().cloned()).collect()
}

/// The groups of the models the last OpenCode session listed, read from CuciCode's settings; an unreadable file lists
/// no free OpenCode models.
pub fn stored_model_groups() -> Vec<ModelGroup> {
    let opencode = cucicode_core::settings::cucicode::user_settings_path().and_then(|path| cucicode_core::settings::cucicode::read_opencode_models(&path)).unwrap_or_default();
    model_groups(&opencode)
}

/// The name a picker shows for a pick, or the pick's model when no group lists it.
pub fn model_name(groups: &[ModelGroup], pick: &ModelPick) -> String {
    groups.iter().flat_map(|group| &group.models).find(|entry| entry.pick == *pick).map(|entry| entry.name.clone()).unwrap_or_else(|| pick.model.clone().unwrap_or_else(|| pick.provider.clone()))
}
