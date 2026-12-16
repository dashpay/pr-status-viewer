//! Changes as they happen, from both stores, in one feed.
//!
//! The service's changes come from its change stream. This computer's
//! register has no stream that another program's changes would show up
//! in: the tool and the app run at the same time on the same file, and
//! each only hears of its own writes. So the file is asked every two
//! seconds for the changes numbered after the last one seen, and at once
//! after every call this program itself makes.

use std::time::Duration;

use decisions_core::api::ChangeEvent;
use decisions_core::ids::StoreKind;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{ConnectionState, Hub};
use crate::local::LocalRegister;
use crate::stream::StreamEvent;

/// How often this computer's register is asked for changes another
/// program made.
pub const LOCAL_POLL: Duration = Duration::from_secs(2);

/// How many changes are read from the file at a time.
const BATCH: u32 = 500;

/// How many changes may wait for the reader before the feed pauses.
const BUFFER: usize = 256;

/// One thing the feed reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubChange {
    /// Something changed in one of the stores. It says which decision or
    /// draft, never what it holds: read it again. The numbers of the two
    /// stores' changes are unrelated.
    Change {
        /// The store it changed in.
        store: StoreKind,
        /// What changed.
        event: ChangeEvent,
    },
    /// Reaching the service now goes differently. After a change to
    /// [`ConnectionState::Connected`], read again what is on screen:
    /// changes made while the service was away are not replayed from
    /// before the first one this feed saw.
    Connection(ConnectionState),
}

/// The feed. Dropping it ends the stream to the service and stops asking
/// the file.
#[derive(Debug)]
pub struct ChangeFeed {
    receiver: mpsc::Receiver<HubChange>,
    tasks: Vec<JoinHandle<()>>,
}

impl ChangeFeed {
    /// The next change. `None` only when nothing can ever arrive: there
    /// is no store to follow.
    pub async fn next(&mut self) -> Option<HubChange> {
        self.receiver.recv().await
    }
}

impl Drop for ChangeFeed {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Hub {
    /// Follows both stores. Every change made to this computer's register
    /// after this returns is reported, whichever program makes it; the
    /// service's are reported from the moment its stream is open.
    pub async fn changes(&self) -> ChangeFeed {
        let (sender, receiver) = mpsc::channel(BUFFER);
        let mut tasks = Vec::new();

        // How reaching the service goes, whenever that changes.
        let mut state = self.inner.state.subscribe();
        let states = sender.clone();
        tasks.push(tokio::spawn(async move {
            while state.changed().await.is_ok() {
                let now = *state.borrow_and_update();
                if states.send(HubChange::Connection(now)).await.is_err() {
                    return;
                }
            }
        }));

        if let Ok(client) = self.client() {
            let mut stream = client.changes(None);
            let hub = self.clone();
            let changes = sender.clone();
            tasks.push(tokio::spawn(async move {
                while let Some(event) = stream.next().await {
                    match event {
                        StreamEvent::Connected => hub.set_state(ConnectionState::Connected),
                        StreamEvent::Lost(error) => {
                            hub.note(error);
                        }
                        StreamEvent::Change(event) => {
                            let change = HubChange::Change {
                                store: StoreKind::Service,
                                event,
                            };
                            if changes.send(change).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }));
        }

        if let Some(local) = self.inner.local.clone() {
            // Read before this returns, so nothing made after it is
            // missed.
            let from = local.latest_seq().await.unwrap_or(0);
            tasks.push(tokio::spawn(follow_local(local, from, sender)));
        }
        ChangeFeed { receiver, tasks }
    }
}

async fn follow_local(local: LocalRegister, from: u64, sender: mpsc::Sender<HubChange>) {
    let mut last = from;
    loop {
        tokio::select! {
            () = tokio::time::sleep(LOCAL_POLL) => {}
            () = local.changed() => {}
        }
        // Until the file has nothing newer. A read that fails is tried
        // again at the next turn.
        while let Ok((events, read_to)) = local.changes_after(last, BATCH).await {
            if read_to == last {
                break;
            }
            last = read_to;
            for event in events {
                let change = HubChange::Change {
                    store: StoreKind::Local,
                    event,
                };
                if sender.send(change).await.is_err() {
                    return;
                }
            }
        }
    }
}
