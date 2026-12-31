//! The files a scan found under a source. The scan's answer only, ❌ never where a
//! file stands: a transfer reads no state back.

use cmdr_fs::app_path::AppPath;

use super::keys::TreePath;
use super::model::{NodeId, TreeModel};

/// What [`TreeModel::walk_files`] tells its caller of.
pub(crate) enum Walked<'a> {
    /// Into this folder. `false` skips what's below it.
    Folder(&'a str),
    /// Out of the last one entered.
    Up,
    File(&'a str),
}

impl TreeModel {
    /// Tells `visit` of every file below the selected `source` by name, folder by folder; the source itself,
    /// a file or a folder, comes first. Nothing for a source this tree doesn't hold, and a folder nobody
    /// walked is one with nothing in it.
    pub(crate) fn walk_files(&self, source: &AppPath, visit: &mut impl FnMut(Walked<'_>) -> bool) {
        enum Next {
            Enter(NodeId),
            Leave,
        }
        let mut stack: Vec<Next> = AppPath::index_in(&self.sources)
            .and_then(|sources| sources.get(source))
            .map(|node| Next::Enter(*node))
            .into_iter()
            .collect();
        while let Some(next) = stack.pop() {
            let Next::Enter(id) = next else {
                visit(Walked::Up);
                continue;
            };
            let name = self.name(id);
            if !self.kind(id).is_folder() {
                visit(Walked::File(name));
            } else if visit(Walked::Folder(name)) {
                stack.push(Next::Leave);
                stack.extend(
                    (0..self.child_count(id))
                        .rev()
                        .map(|at| Next::Enter(self.child_at(id, at))),
                );
            }
        }
    }
}
