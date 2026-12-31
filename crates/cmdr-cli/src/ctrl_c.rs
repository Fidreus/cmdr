//! Ctrl-C while a verb runs. Until Cmdr was asked for something it ends the process, as it does for any
//! command. After that the first one goes to whoever waits (`Heard::CtrlC`), which cancels the job as `cp`
//! would stop, and the second one ends the process whatever it's in the middle of.
//!
//! ❗ Only Ctrl-C. A closed terminal or a `kill` ends the process and leaves the job going in Cmdr: nobody
//! asked for less than all of it, and a copy that's cut short is the one that loses something.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use crate::forward::Heard;
use crate::platform;

/// Whether the next Ctrl-C is somebody's to hear.
#[derive(Clone)]
pub(crate) struct CtrlC(Arc<AtomicBool>);

impl CtrlC {
    /// Tells `heard` about Ctrl-C from [`Self::is_heard`] on.
    ///
    /// ❗ Before any other thread starts: on Unix a signal goes to whichever thread doesn't hold it back.
    pub(crate) fn told_to(heard: Sender<Heard>) -> Self {
        let next_is_heard = Arc::new(AtomicBool::new(false));
        let next = Arc::clone(&next_is_heard);
        platform::on_ctrl_c(Box::new(move || {
            let is_heard = next.swap(false, Ordering::SeqCst);
            if !is_heard || heard.send(Heard::CtrlC).is_err() {
                platform::end_as_ctrl_c_does();
            }
        }));
        Self(next_is_heard)
    }

    /// A Ctrl-C that nobody hears: it ends the process.
    pub(crate) fn unheard() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    /// The next one goes to who waits, and the one after that ends the process.
    pub(crate) fn is_heard(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Nobody waits for one any more, so the next one ends the process. Answers whether one came that nobody
    /// acted on, after a [`Self::is_heard`].
    pub(crate) fn is_over(&self) -> bool {
        !self.0.swap(false, Ordering::SeqCst)
    }

    /// A Ctrl-C as the process gets it.
    #[cfg(test)]
    pub(crate) fn press(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
