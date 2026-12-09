//! Saved local memory, read for the desktop's memories view. Nothing here writes.
use crate::memory::manager::{Manager, Scope};
use crate::Result;
use std::path::Path;

/// One memory file: a scope's index, or one of its topic files.
pub struct MemoryEntry {
    /// "Global" or "Current Project".
    pub scope: &'static str,
    /// "Memory" for the index, otherwise the topic name.
    pub name: String,
    pub text: String,
}

/// Every saved memory for this folder: global first, each scope's index before
/// its topics. Empty files are skipped, so the view never pages through nothing.
pub fn memories(folder: &Path) -> Result<Vec<MemoryEntry>> {
    let home = crate::paths::home()?;
    let manager = Manager::open(&home, &folder.canonicalize()?)?;
    let mut entries = Vec::new();
    for scope in [Scope::Global, Scope::Project] {
        if let Some(text) = manager.load(manager.index(scope))? {
            if !text.trim().is_empty() {
                entries.push(MemoryEntry {
                    scope: scope.label(),
                    name: "Memory".into(),
                    text,
                });
            }
        }
        for topic in manager.topics(scope)? {
            let file = manager.topic(scope, &topic)?;
            if let Some(text) = manager.load(&file)? {
                if !text.trim().is_empty() {
                    entries.push(MemoryEntry {
                        scope: scope.label(),
                        name: topic,
                        text,
                    });
                }
            }
        }
    }
    Ok(entries)
}
