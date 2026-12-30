use super::*;
use api::{reply::Result as Reply, request::Command};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

// A first read has nothing that could expire: a write of somebody else that lands
// during it must not reach the reader as an expired selection.
#[test]
fn first_reads_succeed_while_another_person_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let target = create(&store, &actor, K::Device, "reader's device")?;
    let Reply::Page(page) = call(&store, &actor, Command::Query(query()))? else {
        panic!("page");
    };
    let shown = api::ShownResource {
        target: Some(target.clone()),
        revision: page.items[0].revision,
    };
    let finished = AtomicBool::new(false);
    std::thread::scope(|scope| -> TestResult {
        let writer = scope.spawn(|| {
            let outcome = (0..60).try_for_each(|index| {
                std::thread::sleep(Duration::from_millis(5));
                create(&store, &actor, K::Site, &format!("Site {index}")).map(drop)
            });
            finished.store(true, Ordering::Release);
            outcome
        });
        let mut refused = Vec::new();
        let mut reads = 0;
        while !finished.load(Ordering::Acquire) {
            for command in [
                Command::Query(query()),
                Command::QueryPresence(query()),
                Command::Browse(api::Browse {
                    query: Some(query()),
                    after: Some(shown.clone()),
                }),
                Command::Read(api::Read {
                    target: Some(target.clone()),
                    ..Default::default()
                }),
                Command::NetworkNeighborhood(api::NetworkNeighborhoodQuery {
                    root: Some(target.clone()),
                    ..Default::default()
                }),
            ] {
                reads += 1;
                match call(&store, &actor, command.clone()) {
                    Ok(Reply::Page(current)) => {
                        // Each concurrent commit adds exactly one site. Rows, count and
                        // revision must describe one snapshot even if a newer one exists.
                        assert_eq!(
                            current.total,
                            page.total + (current.revision - page.revision)
                        );
                        assert_eq!(
                            current.items.len() as u64,
                            current.total.min(u64::from(query().limit))
                        );
                    }
                    Ok(_) => {}
                    Err(error) => refused.push(format!("{command:?}: {error:?}")),
                }
            }
        }
        writer.join().expect("writer")?;
        assert!(
            refused.is_empty(),
            "{} of {reads}: {refused:#?}",
            refused.len()
        );
        Ok(())
    })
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
