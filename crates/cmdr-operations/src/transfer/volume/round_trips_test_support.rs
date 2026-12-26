//! [`RoundTrips`]: a source on a server far away. A look and a delete each take a few turns of the
//! runtime there and back, so several are under way at once, and a test hears each step of each: a
//! Cancel lands between one file's answer and its delete while the others' are out. ❌ Never by the
//! clock.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{Volume, VolumeError};
use tokio_util::sync::CancellationToken;

type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, VolumeError>> + Send + 'a>>;

/// How far one request about one item got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// A stat is on its way.
    Asked,
    /// The server read what it answers.
    Answered,
    /// A file's delete is on its way.
    Sent,
    /// The server is through with it, whatever it answers.
    Went,
    /// An emptied folder's delete is on its way.
    FolderSent,
}

type Watcher = Box<dyn Fn(usize, Step, &str) + Send + Sync>;

pub(crate) struct RoundTrips {
    inner: Arc<dyn Volume>,
    at_once: usize,
    /// Extra turns a stat of this path takes to be read.
    slow: Option<(&'static str, usize)>,
    /// It answers "in use" to a delete while another is out, as a WebDAV server that locks does.
    one_delete_at_a_time: bool,
    /// A stat of one file lists its folder, as on a phone.
    like_a_phone: bool,
    deleting: AtomicUsize,
    log: Mutex<Vec<(Step, String)>>,
    watcher: Mutex<Option<Watcher>>,
}

impl RoundTrips {
    /// `inner`, taking `at_once` requests side by side.
    pub(crate) fn to(inner: Arc<dyn Volume>, at_once: usize) -> Self {
        Self {
            inner,
            at_once,
            slow: None,
            one_delete_at_a_time: false,
            like_a_phone: false,
            deleting: AtomicUsize::new(0),
            log: Mutex::default(),
            watcher: Mutex::default(),
        }
    }

    pub(crate) fn slow_to_answer_for(self, path: &'static str, turns: usize) -> Self {
        Self {
            slow: Some((path, turns)),
            ..self
        }
    }

    pub(crate) fn deleting_one_at_a_time(self) -> Self {
        Self {
            one_delete_at_a_time: true,
            ..self
        }
    }

    pub(crate) fn like_a_phone(self) -> Self {
        Self {
            like_a_phone: true,
            ..self
        }
    }

    /// Hears every [`Step`] from now on, with its place in [`Self::log`].
    pub(crate) fn watch(&self, watcher: impl Fn(usize, Step, &str) + Send + Sync + 'static) {
        *self.watcher.lock_ignore_poison() = Some(Box::new(watcher));
    }

    /// Every step so far, in order.
    pub(crate) fn log(&self) -> Vec<(Step, String)> {
        self.log.lock_ignore_poison().clone()
    }

    /// The most files of the folder `dir` that had their turn at one moment, from the first question
    /// about one to its delete's answer.
    pub(crate) fn most_at_once_in(&self, dir: &str) -> usize {
        let inside = format!("{dir}/");
        let mut under_way = std::collections::HashSet::new();
        let mut most = 0;
        for (step, path) in self.log() {
            match step {
                Step::Asked | Step::Sent if path.starts_with(&inside) => {
                    under_way.insert(path);
                }
                Step::Went => {
                    under_way.remove(&path);
                }
                Step::FolderSent if path == dir => {
                    assert!(under_way.is_empty(), "a folder goes once everything in it is through");
                }
                Step::Asked | Step::Sent | Step::Answered | Step::FolderSent => {}
            }
            most = most.max(under_way.len());
        }
        most
    }

    fn tell(&self, step: Step, path: &AppPath) {
        let path = path.wire().into_owned();
        let index = {
            let mut log = self.log.lock_ignore_poison();
            log.push((step, path.clone()));
            log.len() - 1
        };
        if let Some(watcher) = &*self.watcher.lock_ignore_poison() {
            watcher(index, step, &path);
        }
    }

    /// One way: one to three turns, by the path, so the requests of a group drift apart.
    async fn travel(path: &AppPath) {
        let turns = path.wire().bytes().map(usize::from).sum::<usize>() % 3 + 1;
        Self::turns(turns).await;
    }

    async fn turns(count: usize) {
        for _ in 0..count {
            tokio::task::yield_now().await;
        }
    }
}

super::forward_volume_methods!(impl Volume for RoundTrips, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn max_concurrent_ops(&self) -> usize {
        self.at_once
    }

    fn stat_lists_the_parent(&self) -> bool {
        self.like_a_phone
    }

    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> Answer<'a, FileEntry> {
        Box::pin(async move {
            self.tell(Step::Asked, path);
            Self::travel(path).await;
            if let Some((_, turns)) = self.slow.filter(|(slow, _)| path.wire() == *slow) {
                Self::turns(turns).await;
            }
            let row = self.inner.get_metadata(path).await;
            self.tell(Step::Answered, path);
            Self::travel(path).await;
            row
        })
    }

    fn delete<'a>(&'a self, path: &'a AppPath) -> Answer<'a, ()> {
        Box::pin(async move {
            let others = self.deleting.fetch_add(1, Ordering::SeqCst);
            self.tell(Step::Sent, path);
            Self::travel(path).await;
            let answer = if self.one_delete_at_a_time && others > 0 {
                Err(VolumeError::FileInUse(path.wire().into_owned()))
            } else {
                self.inner.delete(path).await
            };
            self.tell(Step::Went, path);
            Self::travel(path).await;
            self.deleting.fetch_sub(1, Ordering::SeqCst);
            answer
        })
    }

    fn delete_directory<'a>(
        &'a self,
        path: &'a AppPath,
        cancel: Option<&'a CancellationToken>,
    ) -> Answer<'a, ()> {
        self.tell(Step::FolderSent, path);
        self.inner.delete_directory(path, cancel)
    }
});
