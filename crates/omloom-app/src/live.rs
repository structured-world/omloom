//! Reports new inventory revisions to open browsers. The shared store is read
//! once per interval for all streams, so changes accepted by another server
//! process are seen as well, and it is not read at all while nobody watches.
use futures_util::stream::{self, Stream};
use omloom_contracts::workspace::InventoryRevision;
use omloom_store::{Error, Store};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, watch};
use tonic::{Code, Status};

#[cfg(test)]
mod tests;

const READ_INTERVAL: Duration = Duration::from_secs(1);
/// The browser treats a clearly longer silence as a lost connection.
pub(crate) const REPEAT_INTERVAL: Duration = Duration::from_secs(10);
pub(crate) const STREAM_LIMIT: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Latest {
    Unread,
    Revision(u64),
    ReadFailed,
    HostStopping,
}

pub(crate) struct InventoryRevisions {
    latest: watch::Sender<Latest>,
    stream_opened: Notify,
    streams: Arc<Semaphore>,
}
impl InventoryRevisions {
    pub(crate) fn new() -> Self {
        Self {
            latest: watch::Sender::new(Latest::Unread),
            stream_opened: Notify::new(),
            streams: Arc::new(Semaphore::new(STREAM_LIMIT)),
        }
    }

    /// Runs until host shutdown and then ends every open stream; a graceful
    /// server shutdown would otherwise wait for idle browsers.
    pub(crate) async fn follow(&self, store: &Arc<Store>, mut shutdown: watch::Receiver<bool>) {
        while !*shutdown.borrow_and_update() {
            let watched = self.latest.receiver_count() > 0;
            tokio::select! {
                result = shutdown.changed() => if result.is_err() { break },
                () = self.stream_opened.notified(), if !watched => {}
                () = tokio::time::sleep(READ_INTERVAL), if watched => {
                    let next = match read_revision(Arc::clone(store), ()).await {
                        Ok((revision, ())) => Latest::Revision(revision),
                        Err(_) => Latest::ReadFailed,
                    };
                    self.latest.send_if_modified(|latest| {
                        std::mem::replace(latest, next) != next
                    });
                }
            }
        }
        self.latest.send_replace(Latest::HostStopping);
    }

    /// The first message comes from a read made after subscribing, so no change
    /// can fall between it and the messages that follow.
    pub(crate) async fn open(
        &self,
        store: Arc<Store>,
    ) -> Result<impl Stream<Item = Result<InventoryRevision, Status>> + Send + use<>, Status> {
        let slot = Arc::clone(&self.streams).try_acquire_owned().map_err(|_| {
            super::status(
                Code::ResourceExhausted,
                "WATCH_LIMIT",
                "Too many open pages are following changes. Refresh reads the current inventory.",
            )
        })?;
        let latest = self.latest.subscribe();
        if *latest.borrow() == Latest::HostStopping {
            return Err(super::status(
                Code::Unavailable,
                "HOST_STOPPING",
                "The host is stopping. Reconnect after it starts again.",
            ));
        }
        self.stream_opened.notify_one();
        let (revision, slot) = read_revision(store, slot).await?;
        Ok(stream::unfold(
            Subscription {
                latest,
                revision,
                phase: Phase::Opened,
                _slot: slot,
            },
            Subscription::next,
        ))
    }
}

enum Phase {
    Opened,
    Following,
    Failed,
}
struct Subscription {
    latest: watch::Receiver<Latest>,
    revision: u64,
    phase: Phase,
    _slot: OwnedSemaphorePermit,
}
impl Subscription {
    async fn next(mut self) -> Option<(Result<InventoryRevision, Status>, Self)> {
        match self.phase {
            Phase::Opened => {
                self.phase = Phase::Following;
                return Some(self.report());
            }
            Phase::Following => {}
            Phase::Failed => return None,
        }
        loop {
            match tokio::time::timeout(REPEAT_INTERVAL, self.latest.changed()).await {
                Err(_) => return Some(self.report()),
                Ok(Err(_)) => return None,
                Ok(Ok(())) => {}
            }
            let latest = *self.latest.borrow_and_update();
            match latest {
                // A shared read started before this stream's own first read may
                // finish after it; the stream never goes back.
                Latest::Revision(revision) if revision > self.revision => {
                    self.revision = revision;
                    return Some(self.report());
                }
                Latest::Unread | Latest::Revision(_) => {}
                Latest::ReadFailed => {
                    self.phase = Phase::Failed;
                    return Some((Err(super::failure(Error::Corrupt)), self));
                }
                Latest::HostStopping => return None,
            }
        }
    }
    fn report(self) -> (Result<InventoryRevision, Status>, Self) {
        let revision = self.revision;
        (Ok(InventoryRevision { revision }), self)
    }
}

/// The read runs to its end even when its caller is cancelled, so it keeps
/// `held`, the caller's admission, until then and hands it back with the result.
async fn read_revision<Held: Send + 'static>(
    store: Arc<Store>,
    held: Held,
) -> Result<(u64, Held), Status> {
    tokio::task::spawn_blocking(move || {
        let usage = store.usage();
        (usage, held)
    })
    .await
    .map_err(|_| {
        super::status(
            Code::Internal,
            "WORKER_FAILURE",
            "The local operation failed.",
        )
    })
    .and_then(|(usage, held)| Ok((usage.map_err(super::failure)?.revision, held)))
}
