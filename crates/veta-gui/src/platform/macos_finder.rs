//! What macOS asks of the app that winit doesn't hand on. On other systems
//! this does nothing.
//!
//! - **Files opened from Finder** (#288): a double-click, "Open With" or a
//!   drop on the Dock icon. macOS doesn't pass them as arguments: it sends
//!   the app a message (the Apple Event "open documents"), so `event` signs
//!   up for it. The files wait here until the window is up and go on like
//!   those of a second launch ([`instance`](super::instance)).
//! - **Quit** (#372): ⌘Q, the menu, the Dock and logging out don't close the
//!   window, as its red button does, but end the whole app. macOS first asks
//!   the app whether it may (`applicationShouldTerminate:`), and takes no
//!   answer as yes. winit 0.30 doesn't answer, so unsaved changes were lost
//!   without a word; `event` answers for it.
//!
//! **The only `unsafe` code in Veta** (decisions 143 and 148) is in `event`,
//! which does nothing else: both are Objective-C calls, which Rust can't
//! check. Another exception needs the owner's study and approval first, also
//! if it would go in this file. Each `unsafe` says why it holds. Remove them
//! when iced uses a winit that hands these on (0.31 lets an app answer
//! macOS itself).

use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// What macOS asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
// Made only on macOS.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Request {
    /// Open these files.
    Open(Vec<PathBuf>),
    /// Quit. macOS was told no, as there are unsaved changes: ask about them,
    /// then exit.
    Quit,
}

/// The requests waiting, picked up by [`incoming`].
static REQUESTS: Mutex<Option<mpsc::UnboundedReceiver<Request>>> = Mutex::new(None);

/// Whether quitting now would lose changes. macOS waits for its answer on the
/// main thread, where the app's own state can't be reached, so the app keeps
/// it here.
static UNSAVED: AtomicBool = AtomicBool::new(false);

/// Says whether quitting now would lose changes, for when macOS asks.
pub fn set_unsaved(unsaved: bool) {
    UNSAVED.store(unsaved, Ordering::Relaxed);
}

/// The answer to macOS asking whether the app may quit. With `unsaved` changes
/// it is no, and the app is told to ask about them, which ends in its own
/// exit. Yes if the app can't be told, or it could never be quit.
#[cfg(any(target_os = "macos", test))]
fn may_quit(unsaved: bool, app: &mpsc::UnboundedSender<Request>) -> bool {
    !unsaved || app.unbounded_send(Request::Quit).is_err()
}

/// Starts listening. Call it once, on the main thread, before the window
/// opens: the files Veta was started with come while it starts.
pub fn listen() {
    #[cfg(target_os = "macos")]
    {
        let files = queue();
        let quit = files.clone();
        let listening = event::sign_up(
            Box::new(move |paths| {
                let _ = files.unbounded_send(Request::Open(paths));
            }),
            Box::new(move || may_quit(UNSAVED.load(Ordering::Relaxed), &quit)),
        );
        if !listening {
            log::warn!("files opened from Finder won't arrive, nor will Quit ask");
        }
    }
}

/// A new queue for [`incoming`] to read.
#[cfg(any(target_os = "macos", test))]
fn queue() -> mpsc::UnboundedSender<Request> {
    let (sender, receiver) = mpsc::unbounded();
    if let Ok(mut slot) = REQUESTS.lock() {
        *slot = Some(receiver);
    }
    sender
}

/// What macOS asks; nothing on other systems.
pub fn incoming() -> impl iced::futures::Stream<Item = Request> {
    let requests = REQUESTS.lock().ok().and_then(|mut slot| slot.take());
    iced::futures::stream::iter(requests).flatten()
}

/// The `unsafe` part: signs up for the event at macOS, and answers it on
/// quitting.
#[cfg(target_os = "macos")]
mod event {
    #![allow(unsafe_code)]
    #![deny(
        clippy::multiple_unsafe_ops_per_block,
        clippy::undocumented_unsafe_blocks
    )]

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, ffi, msg_send, sel};
    use objc2_foundation::{
        NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter,
        NSObject, ns_string,
    };
    use std::path::PathBuf;
    use std::sync::OnceLock;

    /// The codes of the event "open documents" and of its list of files, from
    /// Apple's AppleEvents.h: `kCoreEventClass`, `kAEOpenDocuments` and
    /// `keyDirectObject`.
    const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
    const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
    const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

    /// The answers to "may the app quit?", from Apple's NSApplication.h:
    /// `NSTerminateCancel` and `NSTerminateNow`. Not `NSTerminateLater`: until
    /// the final answer macOS runs the app in a mode for alerts of its own,
    /// where ours may not get its clicks.
    const QUIT_NO: usize = 0;
    const QUIT_YES: usize = 1;

    /// The object winit gives macOS to ask things of (`app_state.rs` in its
    /// source), which lacks an answer about quitting.
    const WINIT_DELEGATE: &std::ffi::CStr = c"WinitApplicationDelegate";

    /// Decides the answer. Here and not in an object of ours, because macOS
    /// asks winit's object.
    static MAY_QUIT: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

    define_class!(
        /// What macOS calls: holds the function to pass the files to.
        // SAFETY: NSObject asks nothing of its subclasses, and there is no
        // `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Box<dyn Fn(Vec<PathBuf>)>]
        #[name = "VetaOpenFiles"]
        struct Receiver;

        impl Receiver {
            /// The app is about to finish starting: the moment to take over
            /// the event, after macOS set its own handler and before it sends
            /// the files the app was started with.
            // SAFETY: a notification's method takes the notification and
            // returns nothing.
            #[unsafe(method(appWillFinishStarting:))]
            fn app_will_finish_starting(&self, _: &NSNotification) {
                let manager = NSAppleEventManager::sharedAppleEventManager();
                // SAFETY: the method exists with these types (the codes are
                // `u32`), `openFiles:reply:` below has the signature macOS
                // calls it with, and `self` is never freed (`sign_up`).
                let () = unsafe {
                    msg_send![
                        &*manager,
                        setEventHandler: self,
                        andSelector: sel!(openFiles:reply:),
                        forEventClass: CORE_EVENT,
                        andEventID: OPEN_DOCUMENTS,
                    ]
                };
                // winit's class exists by now.
                if !AnyClass::get(WINIT_DELEGATE).is_some_and(answer_quit) {
                    log::warn!("Quit won't ask about unsaved changes");
                }
            }

            // SAFETY: an event's method takes the event and the reply to
            // fill in, both descriptors, and returns nothing.
            #[unsafe(method(openFiles:reply:))]
            fn open_files(&self, event: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
                // SAFETY: the method exists with these types; it returns an
                // object or nil.
                let list: Option<Retained<NSAppleEventDescriptor>> =
                    unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
                let files = list.map(|list| paths(&list)).unwrap_or_default();
                if !files.is_empty() {
                    (self.ivars())(files);
                }
            }
        }
    );

    /// What macOS calls to ask whether the app may quit
    /// (`applicationShouldTerminate:`): a plain function with the arguments of
    /// an Objective-C method, none of which it uses.
    extern "C-unwind" fn should_quit(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        match MAY_QUIT.get() {
            Some(may_quit) if !may_quit() => QUIT_NO,
            _ => QUIT_YES,
        }
    }

    /// Makes objects of `class` answer whether the app may quit. Added to
    /// winit's own class, because macOS asks a single object and winit panics
    /// if it isn't its own. Returns false if the class has an answer already,
    /// which is then kept: a newer winit's, and this can go.
    fn answer_quit(class: &AnyClass) -> bool {
        type ShouldQuit = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize;
        // SAFETY: both are pointers to functions, and `Imp` is how a method
        // of any signature is passed: nothing calls it as an `Imp`, macOS
        // does with the signature given below.
        let method = unsafe { std::mem::transmute::<ShouldQuit, Imp>(should_quit) };
        // SAFETY: the class is registered and is never freed; adding a method
        // to such a class is allowed, and never replaces one. The types are
        // those of `should_quit`: returns an unsigned 64-bit number (Q), takes
        // the object (@), the method's name (:) and the app (@).
        let added = unsafe {
            ffi::class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                method,
                c"Q@:@".as_ptr(),
            )
        };
        added.as_bool()
    }

    /// The paths in an event's list of files, or in a single file.
    fn paths(list: &NSAppleEventDescriptor) -> Vec<PathBuf> {
        // Not `to_file_path`, which splits accents from their letters: the
        // same file to macOS, but not the name as written.
        let path = |item: &NSAppleEventDescriptor| {
            let url = item.fileURLValue().filter(|url| url.isFileURL())?;
            Some(PathBuf::from(url.path()?.to_string()))
        };
        match list.numberOfItems() {
            0 => path(list).into_iter().collect(),
            // Counted from 1.
            count => (1..=count)
                .filter_map(|i| path(&*list.descriptorAtIndex(i)?))
                .collect(),
        }
    }

    /// From now on calls `open`, on the main thread, with the files macOS
    /// asks this app to open, and `may_quit` when it asks whether the app may
    /// quit. Returns false if not on the main thread.
    pub fn sign_up(
        open: Box<dyn Fn(Vec<PathBuf>)>,
        may_quit: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> bool {
        let Some(main_thread) = MainThreadMarker::new() else {
            return false;
        };
        let _ = MAY_QUIT.set(may_quit);
        let receiver = Receiver::alloc(main_thread).set_ivars(open);
        // SAFETY: `init` is NSObject's, which every subclass may use.
        let receiver: Retained<Receiver> = unsafe { msg_send![super(receiver), init] };
        // SAFETY: the method named takes a notification, as this one sends,
        // and the receiver is never freed (next line).
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &receiver,
                sel!(appWillFinishStarting:),
                Some(ns_string!("NSApplicationWillFinishLaunchingNotification")),
                None,
            );
        }
        // Kept until the process ends: macOS doesn't keep it alive itself and
        // would call an object that is gone.
        std::mem::forget(receiver);
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2_foundation::NSURL;
        use std::path::Path;

        define_class!(
            // SAFETY: NSObject asks nothing of its subclasses, and there is no
            // `Drop`.
            #[unsafe(super(NSObject))]
            #[name = "VetaTestDelegate"]
            struct Delegate;
        );

        #[test]
        fn quitting_asks_the_app() {
            use objc2::{AnyThread, ClassType};
            use std::sync::atomic::{AtomicBool, Ordering};
            static SAVED: AtomicBool = AtomicBool::new(true);

            assert!(answer_quit(Delegate::class()));
            assert!(!answer_quit(Delegate::class()), "never replaces an answer");
            // SAFETY: `init` is NSObject's, which every subclass may use.
            let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
            let asked = || -> usize {
                // SAFETY: added above with these types.
                unsafe { msg_send![&*delegate, applicationShouldTerminate: &*delegate] }
            };
            assert_eq!(asked(), QUIT_YES, "nobody to ask yet");
            let _ = MAY_QUIT.set(Box::new(|| SAVED.load(Ordering::Relaxed)));
            assert_eq!(asked(), QUIT_YES);
            SAVED.store(false, Ordering::Relaxed);
            assert_eq!(asked(), QUIT_NO);
        }

        fn file(path: &str) -> Retained<NSAppleEventDescriptor> {
            let url = NSURL::from_file_path(path).expect("a path");
            NSAppleEventDescriptor::descriptorWithFileURL(&url)
        }

        #[test]
        fn paths_are_read_from_the_event() {
            assert_eq!(
                paths(&file("/tmp/a.parquet")),
                [Path::new("/tmp/a.parquet")]
            );

            let list = NSAppleEventDescriptor::listDescriptor();
            assert!(paths(&list).is_empty());
            // An index of 0 adds at the end.
            list.insertDescriptor_atIndex(&file("/tmp/with space.parquet"), 0);
            list.insertDescriptor_atIndex(&file("/tmp/año.parquet"), 0);
            assert_eq!(
                paths(&list),
                [
                    Path::new("/tmp/with space.parquet"),
                    Path::new("/tmp/año.parquet")
                ]
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::futures::FutureExt;

    #[test]
    fn quit_is_refused_only_with_unsaved_changes() {
        let (app, mut requests) = mpsc::unbounded();
        assert!(may_quit(false, &app));
        assert!(!may_quit(true, &app));
        assert_eq!(requests.next().now_or_never(), Some(Some(Request::Quit)));
        assert_eq!(requests.next().now_or_never(), None, "asked once");
        drop(requests);
        assert!(may_quit(true, &app), "nobody left to ask the user");
    }

    #[test]
    fn files_opened_before_the_window_is_up_wait_for_it() {
        let sender = queue();
        let early = Request::Open(vec!["/a.parquet".into(), "/b.parquet".into()]);
        sender.unbounded_send(early.clone()).unwrap();
        let mut incoming = std::pin::pin!(incoming());
        assert_eq!(incoming.next().now_or_never(), Some(Some(early)));
        assert_eq!(incoming.next().now_or_never(), None, "waits for more");
        let late = Request::Open(vec!["/c.parquet".into()]);
        sender.unbounded_send(late.clone()).unwrap();
        assert_eq!(incoming.next().now_or_never(), Some(Some(late)));
    }
}
