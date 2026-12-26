//! Files opened from Finder on macOS (#288): a double-click, "Open With" or a
//! drop on the Dock icon. macOS doesn't pass them as arguments: it sends the
//! app a message (the Apple Event "open documents"), which winit doesn't hand
//! on, so `event` signs up for it. The files wait here until the window is up
//! and go on like those of a second launch ([`instance`](super::instance)).
//! On other systems files come as arguments, and this does nothing.
//!
//! **The only `unsafe` code in Veta** (decision 143) is in `event`, which
//! does nothing else. Another exception needs the owner's study and approval
//! first, also if it would go in this file. Each `unsafe` says why it holds.

use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use std::path::PathBuf;
use std::sync::Mutex;

/// The files waiting, picked up by [`incoming`].
static OPENED: Mutex<Option<mpsc::UnboundedReceiver<Vec<PathBuf>>>> = Mutex::new(None);

/// Starts listening. Call it once, on the main thread, before the window
/// opens: the files Veta was started with come while it starts.
pub fn listen() {
    #[cfg(target_os = "macos")]
    {
        let sender = queue();
        let listening = event::sign_up(Box::new(move |files| {
            let _ = sender.unbounded_send(files);
        }));
        if !listening {
            log::warn!("files opened from Finder won't arrive");
        }
    }
}

/// A new queue for [`incoming`] to read.
#[cfg(any(target_os = "macos", test))]
fn queue() -> mpsc::UnboundedSender<Vec<PathBuf>> {
    let (sender, receiver) = mpsc::unbounded();
    if let Ok(mut slot) = OPENED.lock() {
        *slot = Some(receiver);
    }
    sender
}

/// The files opened from Finder; none on other systems.
pub fn incoming() -> impl iced::futures::Stream<Item = Vec<PathBuf>> {
    let opened = OPENED.lock().ok().and_then(|mut slot| slot.take());
    iced::futures::stream::iter(opened).flatten()
}

/// The `unsafe` part: signs up for the event at macOS.
#[cfg(target_os = "macos")]
mod event {
    #![allow(unsafe_code)]
    #![deny(
        clippy::multiple_unsafe_ops_per_block,
        clippy::undocumented_unsafe_blocks
    )]

    use objc2::rc::Retained;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_foundation::{
        NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter,
        NSObject, ns_string,
    };
    use std::path::PathBuf;

    /// The codes of the event "open documents" and of its list of files, from
    /// Apple's AppleEvents.h: `kCoreEventClass`, `kAEOpenDocuments` and
    /// `keyDirectObject`.
    const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
    const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
    const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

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
    /// asks this app to open. Returns false if not on the main thread.
    pub fn sign_up(open: Box<dyn Fn(Vec<PathBuf>)>) -> bool {
        let Some(main_thread) = MainThreadMarker::new() else {
            return false;
        };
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
    fn files_opened_before_the_window_is_up_wait_for_it() {
        let sender = queue();
        let early = vec![PathBuf::from("/a.parquet"), PathBuf::from("/b.parquet")];
        sender.unbounded_send(early.clone()).unwrap();
        let mut incoming = std::pin::pin!(incoming());
        assert_eq!(incoming.next().now_or_never(), Some(Some(early)));
        assert_eq!(incoming.next().now_or_never(), None, "waits for more");
        let late = vec![PathBuf::from("/c.parquet")];
        sender.unbounded_send(late.clone()).unwrap();
        assert_eq!(incoming.next().now_or_never(), Some(Some(late)));
    }
}
