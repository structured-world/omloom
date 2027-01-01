use super::*;
use crate::{codec::AdmittedFrame, fixture, policy};
use futures_util::{FutureExt, StreamExt};
use omloom_contracts::workspace::{
    Query, Request, SaveView, SavedView, WatchRequest, request::Command,
};
use std::pin::pin;
use tonic_types::StatusExt;

struct Host {
    revisions: Arc<InventoryRevisions>,
    store: Arc<Store>,
    stop: watch::Sender<bool>,
    follower: tokio::task::JoinHandle<()>,
    _data: tempfile::TempDir,
}
fn host() -> Host {
    #[cfg(feature = "diagnostics")]
    omloom_store::skip_diagnostic_drive_cache_flush();
    let data = tempfile::tempdir().expect("data directory");
    let store = Arc::new(Store::open(data.path(), policy()).expect("store"));
    let revisions = Arc::new(InventoryRevisions::new());
    let (stop, shutdown) = watch::channel(false);
    let follower = tokio::spawn({
        let (revisions, store) = (Arc::clone(&revisions), Arc::clone(&store));
        async move { revisions.follow(&store, shutdown).await }
    });
    Host {
        revisions,
        store,
        stop,
        follower,
        _data: data,
    }
}
fn change(store: &Store, name: &str) {
    let command = Command::SaveView(SaveView {
        view: Some(SavedView {
            name: name.into(),
            query: Some(Box::new(Query {
                limit: 25,
                ..Default::default()
            })),
            ..Default::default()
        }),
        ..Default::default()
    });
    let request = Request {
        command: Some(command),
        ..Default::default()
    };
    let context = fixture("operator").expect("fixture");
    store.workspace(&context, request, 1).expect("saved view");
}
fn reason(status: &Status) -> String {
    status
        .get_error_details()
        .error_info()
        .expect("canonical error")
        .reason
        .clone()
}

// A page must learn the revision it starts from, then see an accepted change
// without asking; a missed first read would leave it on an unknown basis.
#[tokio::test]
async fn reports_the_current_revision_then_an_accepted_change() {
    let host = host();
    let before = host.store.usage().expect("usage").revision;
    let mut stream = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    let first = stream.next().await.expect("message").expect("revision");
    assert_eq!(first.revision, before);
    change(&host.store, "Racks");
    let after = host.store.usage().expect("usage").revision;
    assert!(after > before);
    let next = stream.next().await.expect("message").expect("revision");
    assert_eq!(next.revision, after);
}

// Two pages share one store reader, so both must receive the same change.
#[tokio::test]
async fn every_open_stream_receives_the_change() {
    let host = host();
    let mut one = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    let mut two = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    one.next().await.expect("message").expect("revision");
    two.next().await.expect("message").expect("revision");
    change(&host.store, "Racks");
    let after = host.store.usage().expect("usage").revision;
    for stream in [&mut one, &mut two] {
        let next = stream.next().await.expect("message").expect("revision");
        assert_eq!(next.revision, after);
    }
}

// Silence must mean a lost connection, so an unchanged inventory still speaks,
// and watching must not itself change the store.
#[tokio::test]
async fn repeats_an_unchanged_revision_without_writing() {
    let host = host();
    let before = host.store.usage().expect("usage");
    let mut stream = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    let first = stream.next().await.expect("message").expect("revision");
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let repeated = stream.next().await.expect("message").expect("revision");
    assert_eq!(repeated.revision, first.revision);
    assert!(started.elapsed() >= REPEAT_INTERVAL);
    let after = host.store.usage().expect("usage");
    assert_eq!(
        (after.revision, after.rows, after.bytes),
        (before.revision, before.rows, before.bytes)
    );
}

// Idle pages are bounded on their own; closing one must free its place.
#[tokio::test]
async fn refuses_streams_over_the_limit_until_one_closes() {
    let host = host();
    let mut open = Vec::with_capacity(STREAM_LIMIT);
    for _ in 0..STREAM_LIMIT {
        open.push(
            host.revisions
                .open(Arc::clone(&host.store))
                .await
                .expect("stream"),
        );
    }
    let refused = host
        .revisions
        .open(Arc::clone(&host.store))
        .await
        .err()
        .expect("limit");
    assert_eq!(refused.code(), Code::ResourceExhausted);
    assert_eq!(reason(&refused), "WATCH_LIMIT");
    open.pop();
    assert!(host.revisions.open(Arc::clone(&host.store)).await.is_ok());
}

// Cancelling a request does not cancel its store read. A place freed at once
// would let repeated opening and cancelling queue reads without a bound.
#[test]
fn a_cancelled_request_keeps_its_place_until_its_read_ends() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let host = host();
        // Every read waits behind this job on the only blocking thread.
        let (finish, wait) = std::sync::mpsc::channel::<()>();
        let busy = tokio::task::spawn_blocking(move || wait.recv());
        for _ in 0..STREAM_LIMIT {
            let cancelled = host
                .revisions
                .open(Arc::clone(&host.store))
                .now_or_never()
                .is_none();
            assert!(cancelled, "the read must still be waiting");
        }
        let refused = host
            .revisions
            .open(Arc::clone(&host.store))
            .now_or_never()
            .expect("refused without another read")
            .err()
            .expect("limit");
        assert_eq!(refused.code(), Code::ResourceExhausted);
        assert_eq!(reason(&refused), "WATCH_LIMIT");

        finish.send(()).expect("busy job");
        busy.await.expect("busy job").expect("signal");
        let all = u32::try_from(STREAM_LIMIT).expect("limit");
        drop(
            host.revisions
                .streams
                .acquire_many(all)
                .await
                .expect("every place returns"),
        );
        assert!(host.revisions.open(Arc::clone(&host.store)).await.is_ok());
    });
}

// Graceful shutdown waits for connections; an idle page must not hold it, and
// a page arriving during shutdown must be refused rather than left silent.
#[tokio::test]
async fn shutdown_ends_open_streams_and_refuses_new_ones() {
    let host = host();
    let mut stream = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    stream.next().await.expect("message").expect("revision");
    host.stop.send_replace(true);
    assert!(stream.next().await.is_none());
    host.follower.await.expect("follower");
    let refused = host
        .revisions
        .open(Arc::clone(&host.store))
        .await
        .err()
        .expect("stopping");
    assert_eq!(refused.code(), Code::Unavailable);
    assert_eq!(reason(&refused), "HOST_STOPPING");
}

// A failed shared read must be reported once and end the stream, never repeat
// the last revision as if it were still known to be current.
#[tokio::test]
async fn a_failed_read_ends_the_stream_with_its_status() {
    let host = host();
    let mut stream = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    stream.next().await.expect("message").expect("revision");
    host.revisions.latest.send_replace(Latest::ReadFailed);
    let failure = stream.next().await.expect("message").expect_err("failure");
    assert_eq!(failure.code(), Code::Internal);
    assert_eq!(reason(&failure), "STORAGE_FAILURE");
    assert!(stream.next().await.is_none());
}

// A shared read that started before the stream's own first read may finish
// later; an older revision must not reach the page.
#[tokio::test]
async fn an_older_revision_is_not_reported() {
    let host = host();
    change(&host.store, "Racks");
    let mut stream = pin!(
        host.revisions
            .open(Arc::clone(&host.store))
            .await
            .expect("stream")
    );
    let first = stream.next().await.expect("message").expect("revision");
    host.revisions
        .latest
        .send_replace(Latest::Revision(first.revision - 1));
    change(&host.store, "Networks");
    let next = stream.next().await.expect("message").expect("revision");
    assert!(next.revision > first.revision);
}

// The request selects nothing, so a caller cannot smuggle a scope into it.
#[test]
fn a_watch_request_with_any_field_is_refused() {
    assert!(WatchRequest::admit(&[]).is_ok());
    let refused = WatchRequest::admit(&[0x08, 0x01]).expect_err("unknown field");
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert_eq!(reason(&refused), "INVALID_FRAME");
}
