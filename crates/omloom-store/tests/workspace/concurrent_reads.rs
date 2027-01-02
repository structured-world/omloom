use super::*;
use api::{reply::Result as Reply, request::Command};
use std::sync::{
    Mutex, PoisonError,
    mpsc::{Receiver, Sender, channel},
};

/// A write to let through before one statement of a read.
struct Interruption {
    statements_before: usize,
    write: Sender<()>,
    written: Receiver<()>,
}

static INTERRUPTION: Mutex<Option<Interruption>> = Mutex::new(None);

/// The interruption whose turn has come. It leaves its place first, so the statements of
/// the writer itself pass.
fn due_interruption() -> Option<Interruption> {
    let mut waiting = INTERRUPTION.lock().unwrap_or_else(PoisonError::into_inner);
    match waiting.as_mut() {
        Some(next) if next.statements_before > 0 => {
            next.statements_before -= 1;
            None
        }
        _ => waiting.take(),
    }
}

// A first read has nothing that could expire: a write of somebody else that lands
// during it must not reach the reader as an expired selection.
#[test]
fn first_reads_succeed_while_another_person_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    store.set_diagnostic_query_check(|_, _| {
        if let Some(due) = due_interruption() {
            due.write.send(()).expect("the writer waits for its turn");
            due.written.recv().expect("the writer commits");
        }
    });
    let store = store;
    let actor = operator();
    let target = create(&store, &actor, K::Device, "reader's device")?;
    let Reply::Page(page) = call(&store, &actor, Command::Query(query()))? else {
        panic!("page");
    };
    let shown = api::ShownResource {
        target: Some(target.clone()),
        revision: page.items[0].revision,
    };
    for command in [
        Command::Query(query()),
        Command::QueryPresence(query()),
        Command::Browse(api::Browse {
            query: Some(query()),
            after: Some(shown),
            scope: None,
        }),
        Command::Read(api::Read {
            target: Some(target.clone()),
            ..Default::default()
        }),
        Command::NetworkNeighborhood(api::NetworkNeighborhoodQuery {
            root: Some(target),
            ..Default::default()
        }),
    ] {
        for statements_before in 0..2 {
            let (write, turn) = channel();
            let (commit, written) = channel();
            let revision = store.usage()?.revision;
            let reply = std::thread::scope(|scope| {
                let (store, actor) = (&store, &actor);
                let writer = scope.spawn(move || {
                    turn.recv().expect("the read reaches its statement");
                    let site = create(store, actor, K::Site, "Written during a read");
                    commit.send(()).expect("the read waits for the commit");
                    site
                });
                *INTERRUPTION.lock().unwrap_or_else(PoisonError::into_inner) = Some(Interruption {
                    statements_before,
                    write,
                    written,
                });
                let reply = call(store, actor, command.clone());
                writer.join().expect("writer").map(|_| reply)
            })?;
            assert_eq!(store.usage()?.revision, revision + 1);
            let reply =
                reply.map_err(|error| format!("{command:?} at {statements_before}: {error:?}"))?;
            if let Reply::Page(current) = reply {
                // Each commit adds exactly one site. Rows, count and revision must
                // describe one snapshot even if a newer one exists.
                assert_eq!(
                    current.total,
                    page.total + (current.revision - page.revision)
                );
                assert_eq!(
                    current.items.len() as u64,
                    current.total.min(u64::from(query().limit))
                );
            }
        }
    }
    Ok(())
}

// A reader that shows a resource beside its list must see which of the two is older,
// even when the change between the reads concerned another resource.
#[test]
fn a_resource_and_its_list_name_the_revision_they_were_read_at() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let target = create(&store, &actor, K::Device, "Shared device")?;
    let whole = api::Read {
        target: Some(target),
        ..Default::default()
    };
    let reads = [
        whole.clone(),
        api::Read {
            accepted_field: Some("name".into()),
            ..whole.clone()
        },
        api::Read {
            power_inputs: true,
            ..whole
        },
    ];
    let mut before = 0;
    for index in 0..2 {
        create(&store, &actor, K::Site, &format!("Site {index}"))?;
        let Reply::Page(page) = call(&store, &actor, Command::Query(query()))? else {
            panic!("page");
        };
        assert!(page.revision > before);
        before = page.revision;
        for read in &reads {
            let Reply::Detail(detail) = call(&store, &actor, Command::Read(read.clone()))? else {
                panic!("detail");
            };
            assert_eq!(detail.revision, page.revision, "{read:?}");
        }
    }
    Ok(())
}

// A page cursor belongs to one revision: its continuation still expires explicitly.
#[test]
fn a_continued_page_expires_after_a_write() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    for index in 0..3 {
        create(&store, &actor, K::Site, &format!("Site {index}"))?;
    }
    let first = api::Query {
        limit: 1,
        ..query()
    };
    let Reply::Page(page) = call(&store, &actor, Command::Query(first.clone()))? else {
        panic!("page");
    };
    assert!(page.next.is_some());
    create(&store, &actor, K::Site, "Later site")?;
    let continued = call(
        &store,
        &actor,
        Command::Query(api::Query {
            cursor: page.next,
            ..first
        }),
    );
    assert!(matches!(continued, Err(Error::Expired)), "{continued:?}");
    Ok(())
}
