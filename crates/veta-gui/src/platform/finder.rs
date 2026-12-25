//! Files opened from Finder on macOS (#288): `veta-macos` receives them,
//! this keeps them until the window is up and passes them on, like the files
//! of a second launch ([`instance`](super::instance)).

use iced::futures::StreamExt;
use iced::futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use std::path::PathBuf;
use std::sync::Mutex;

/// The files waiting, picked up by [`incoming`].
static OPENED: Mutex<Option<UnboundedReceiver<Vec<PathBuf>>>> = Mutex::new(None);

/// Starts listening. Call it on the main thread, before the window opens:
/// the files Veta was started with come while it starts.
pub fn listen() {
    let sender = queue();
    let listening = veta_macos::on_open_files(move |files| {
        let _ = sender.unbounded_send(files);
    });
    if cfg!(target_os = "macos") && !listening {
        log::warn!("files opened from Finder won't arrive");
    }
}

/// A new queue for [`incoming`] to read.
fn queue() -> UnboundedSender<Vec<PathBuf>> {
    let (sender, receiver) = unbounded();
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
