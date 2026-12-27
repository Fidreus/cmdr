//! macOS: AppKit asks the app delegate `applicationShouldTerminate:` before `terminate:` ends the process.
//!
//! Everything a person or the system quits with goes through `terminate:`: ⌘Q and the app menu's Quit, the
//! Dock's Quit, a quit Apple event (`osascript`, an installer), a logout, a restart, a shutdown. ❗ None of
//! them is a `RunEvent::ExitRequested`: tao hears only `applicationWillTerminate:`, which is
//! `RunEvent::Exit`, when it's too late to ask. So this is their one way to the gate.

use std::panic::{AssertUnwindSafe, catch_unwind};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
use tauri::AppHandle;

use super::AnswerOs;
use crate::platform::macos_app_delegate::add_method;
use crate::quit::OsQuitAnswer;

pub(crate) fn install(app: &AppHandle, answer: AnswerOs) {
    let app = app.clone();
    // `- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender`, as a block, which
    // gets the delegate first and no selector. A block, so what it needs rides along and no global has to hold it.
    let should_terminate = RcBlock::new(move |_delegate: *mut AnyObject, _sender: *mut AnyObject| {
        // ❗ Everything inside `catch_unwind`: a panic unwinding into Objective-C is undefined behavior.
        match catch_unwind(AssertUnwindSafe(|| answer(&app, is_session_ending()))) {
            Ok(OsQuitAnswer::Now) => NSApplicationTerminateReply::TerminateNow,
            Ok(OsQuitAnswer::NotNow) => NSApplicationTerminateReply::TerminateCancel,
            Ok(OsQuitAnswer::Later) => NSApplicationTerminateReply::TerminateLater,
            // A Cmdr that can't be quit is worse than one that didn't ask.
            Err(_) => NSApplicationTerminateReply::TerminateNow,
        }
    });
    // SAFETY: the block takes the receiver and one object and returns an `NSUInteger`, which is what
    // `imp_implementationWithBlock` asks of a method of the encoding `"Q@:@"`, the one named here. The
    // runtime copies the block and keeps it as long as the method, so forever. It catches every panic.
    unsafe {
        let block: *const _ = &*should_terminate;
        let imp = objc2::ffi::imp_implementationWithBlock(block.cast_mut().cast());
        add_method(sel!(applicationShouldTerminate:), imp, c"Q@:@", "asking before a quit");
    }
}

/// Whether the quit AppKit asks about is part of a logout, a restart, or a shutdown: the quit Apple event
/// then carries a reason (`kAEQuitReason`), which one from the Dock or a script lacks. ⌘Q has no event.
fn is_session_ending() -> bool {
    /// `kAEQuitApplication`, `'quit'`.
    const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");
    /// `kAEQuitReason`, `'why?'`.
    const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

    let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
        return false;
    };
    // By message, like `background/platform/macos.rs`: the typed bindings need a feature that re-resolves
    // the lockfile.
    // SAFETY: `eventID` returns an `AEEventID` (`FourCharCode`, a `u32`) and takes nothing.
    let event_id: u32 = unsafe { msg_send![&*event, eventID] };
    if event_id != QUIT_APPLICATION {
        return false;
    }
    // SAFETY: `attributeDescriptorForKeyword:` takes an `AEKeyword` (`u32`) and returns a nullable,
    // autoreleased descriptor, which `Retained` takes a strong reference to.
    let reason: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*event, attributeDescriptorForKeyword: QUIT_REASON] };
    reason.is_some()
}

/// ❗ From the main queue, never right here: `true` ends in `applicationWillTerminate:`, which runs Tauri's
/// handler, and the caller may be inside that handler already.
pub(crate) fn answer_session_end(may_end: bool) {
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(may_end);
    });
}
