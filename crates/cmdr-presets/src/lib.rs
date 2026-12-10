//! The rules of a named presets list: the user's order, one preset per name, a cap
//! on new ones, and ids that stay unique.
//!
//! Pure `Vec` work over any [`Preset`], so every feature's list behaves the same:
//! Multi-rename's (`cmdr-multi-rename`'s `presets`) and Synchronize folders'
//! (`cmdr-sync`'s `presets`). What a preset holds, and its file, stay with each
//! feature. `CLAUDE.md` has the must-knows.
#![warn(unused_crate_dependencies)]

use serde::{Deserialize, Serialize};

/// How many presets a list holds; saving a new one past it is refused.
pub const MAX_PRESETS: usize = 200;

/// One entry in a presets list: the facts the list rules read and write.
pub trait Preset {
    /// Stable across renames and moves; what a caller moves, renames, and deletes by.
    fn id(&self) -> &str;

    /// Replaces the id. Called only when a new preset's id is empty or one the list
    /// already holds.
    fn set_id(&mut self, id: String);

    /// What the user called it.
    fn name(&self) -> &str;

    /// Replaces the name, already trimmed.
    fn set_name(&mut self, name: String);

    /// A preset is its name, trimmed and in any case: saving under a name that's
    /// taken replaces that preset.
    fn key(&self) -> String {
        name_key(self.name())
    }
}

/// The key a name makes: trimmed and lowercased. A host matching a name against the
/// list (seeding, say) folds it the same way.
pub fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Why a save didn't change the list. Typed, so the UI words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PresetSaveRefusal {
    /// The list holds `max` presets already, and this name is a new one.
    ListFull {
        /// The cap the save ran with.
        max: u32,
    },
}

/// Which way Move up / Move down takes a preset in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PresetMove {
    /// Toward the top.
    Up,
    /// Toward the bottom.
    Down,
}

/// Saves `preset` (its name trimmed): over the preset with its name, where that one
/// stands, or as a new one at the end, so no other preset's number moves. A new one
/// past `max` is refused, and the list stays as it was.
pub fn save_in<P: Preset>(presets: &mut Vec<P>, mut preset: P, max: usize) -> Result<(), PresetSaveRefusal> {
    let name = preset.name().trim().to_string();
    preset.set_name(name);
    let key = preset.key();
    if let Some(at) = presets.iter().position(|p| p.key() == key) {
        presets[at] = preset;
        // A list that somehow grew two presets with one name heals here.
        let id = presets[at].id().to_string();
        presets.retain(|p| p.id() == id || p.key() != key);
        return Ok(());
    }
    if presets.len() >= max {
        return Err(PresetSaveRefusal::ListFull {
            max: u32::try_from(max).unwrap_or(u32::MAX),
        });
    }
    // Keep ids unique even when the caller hands over one the list holds.
    if preset.id().is_empty() || presets.iter().any(|p| p.id() == preset.id()) {
        preset.set_id(uuid::Uuid::new_v4().to_string());
    }
    presets.push(preset);
    Ok(())
}

/// Swaps preset `id` with its neighbor above or below. Returns whether it moved:
/// `false` at that end of the list, or for an unknown id.
pub fn move_in<P: Preset>(presets: &mut [P], id: &str, direction: PresetMove) -> bool {
    let Some(at) = presets.iter().position(|p| p.id() == id) else {
        return false;
    };
    let to = match direction {
        PresetMove::Up => at.checked_sub(1),
        PresetMove::Down => Some(at + 1).filter(|&to| to < presets.len()),
    };
    let Some(to) = to else {
        return false;
    };
    presets.swap(at, to);
    true
}

/// Deletes preset `id`; the rest keep their order. Returns whether it was there.
pub fn delete_in<P: Preset>(presets: &mut Vec<P>, id: &str) -> bool {
    let before = presets.len();
    presets.retain(|p| p.id() != id);
    presets.len() != before
}

/// Renames preset `id` to `name` (trimmed) where it stands in the list. Another
/// preset already called that is dropped: a preset is its name, and the UI asks
/// before replacing one. Returns whether anything changed: `false` for an unknown
/// id, an empty name, or the same name.
pub fn rename_in<P: Preset>(presets: &mut Vec<P>, id: &str, name: &str) -> bool {
    let name = name.trim();
    let Some(at) = presets.iter().position(|p| p.id() == id) else {
        return false;
    };
    if name.is_empty() || presets[at].name() == name {
        return false;
    }
    presets[at].set_name(name.to_string());
    let key = presets[at].key();
    presets.retain(|p| p.id() == id || p.key() != key);
    true
}

#[cfg(test)]
mod tests;
