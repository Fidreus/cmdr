//! The trees a transfer session holds on OTHER shares of its server, so a
//! server-side copy from a sibling share (`copy.rs`) opens its source on the
//! same session as its destination.
//!
//! - ❗ **One session for both ends is the whole point.** Copychunk names its
//!   source by a resume key, and the key is valid only in the session that
//!   requested it (MS-SMB2 §3.3.5.15.6). The source volume's own sessions can't
//!   take part; a TREE_CONNECT to its share on THIS session can.
//! - **Kept for the session's life**: a 1,000-file move between two shares pays
//!   one TREE_CONNECT, not one per file. The trees go with the member that holds
//!   them, so a reconnect or the idle close never hands out a stale one.
//! - **Keyed by share name as the volume spells it.** Single-flight per member:
//!   concurrent first copies wait for ONE connect (smb2 bounds it).

use std::collections::HashMap;
use std::sync::Arc;

use smb2::client::Connection;
use smb2::client::tree::Tree;

#[derive(Default)]
pub(super) struct SiblingTrees {
    trees: tokio::sync::Mutex<HashMap<String, Arc<Tree>>>,
}

impl SiblingTrees {
    /// The tree on `share`, connecting it on `conn` the first time.
    pub(super) async fn tree(&self, conn: &mut Connection, share: &str) -> Result<Arc<Tree>, smb2::Error> {
        let mut trees = self.trees.lock().await;
        if let Some(tree) = trees.get(share) {
            return Ok(Arc::clone(tree));
        }
        let tree = Arc::new(Tree::connect(conn, share).await?);
        trees.insert(share.to_string(), Arc::clone(&tree));
        Ok(tree)
    }

    /// Drops the kept tree on `share`, after a call on it failed: the server may
    /// have disconnected it, and the next copy connects a fresh one.
    pub(super) async fn forget(&self, share: &str) {
        self.trees.lock().await.remove(share);
    }

    #[cfg(test)]
    pub(super) async fn len_for_test(&self) -> usize {
        self.trees.lock().await.len()
    }
}
