//! Teaches the app delegate to answer a question AppKit asks and tao doesn't.
//!
//! tao's delegate class (`TaoAppDelegateParent`) implements few of `NSApplicationDelegate`'s methods, and
//! AppKit falls back to its default for the rest. Adding a method to the live class is enough to answer
//! one: no swizzle, and nothing of tao's to forward to.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::NSApplication;

const LOG_TARGET: &str = "platform::app_delegate";

/// The app delegate. `None` before tao installs it, which can't happen after `RunEvent::Ready`, but is
/// answered rather than asserted: AppKit callbacks ask too.
pub(crate) fn app_delegate(mtm: MainThreadMarker) -> Option<Retained<AnyObject>> {
    let app = NSApplication::sharedApplication(mtm);
    let delegate = app.delegate()?;
    // SAFETY: every Objective-C object answers `-self` with itself; the cast to `AnyObject` erases the
    // protocol type without changing the pointer. Main thread, which `mtm` witnesses.
    Some(unsafe { msg_send![&*delegate, self] })
}

/// Adds one method to the app delegate's class, refusing to replace one that's there. Call it from
/// `RunEvent::Ready` on: tao has installed its delegate by then.
///
/// A selector that has appeared since (a tao upgrade that implements it) means the answer is a swizzle,
/// not an add, and silently overwriting theirs would break whatever they added it for. So: log loudly
/// and leave `what` off.
///
/// # Safety
/// `imp` must follow the ObjC calling convention for `selector` with a signature that matches `types` (an
/// `extern "C-unwind"` function, or a block made into one), and it must not let a panic out.
pub(crate) unsafe fn add_method(selector: Sel, imp: Imp, types: &std::ffi::CStr, what: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        log::warn!(target: LOG_TARGET, "asked off the main thread, which leaves {what} switched off");
        return;
    };
    let Some(delegate) = app_delegate(mtm) else {
        log::warn!(target: LOG_TARGET, "NSApplication has no delegate yet, which leaves {what} switched off");
        return;
    };
    let cls: &AnyClass = delegate.class();
    if cls.instance_method(selector).is_some() {
        log::warn!(
            target: LOG_TARGET,
            "{:?} already implements `{selector:?}`, which leaves {what} switched off. \
             Something upstream (most likely a tao upgrade) grew this method; \
             adopting it now needs a swizzle that forwards to theirs, rather than an add.",
            cls.name() // allowed-log-private: an Objective-C class name, not a user value
        );
        return;
    }
    // SAFETY: forwarded from the caller's contract, plus the guard above, which means this adds a method
    // rather than replacing one. The class is registered and lives as long as the process.
    let added =
        unsafe { objc2::ffi::class_addMethod(cls as *const AnyClass as *mut AnyClass, selector, imp, types.as_ptr()) };
    if !added.as_bool() {
        log::warn!(target: LOG_TARGET, "the runtime refused `{selector:?}`, which leaves {what} switched off");
    }
}
