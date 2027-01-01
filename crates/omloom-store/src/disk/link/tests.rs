use super::*;
use crate::disk::{Store, props, stored::resource_props};
use crate::{Budget, CLASSES, Policy};
use omloom_contracts::ids::{AssetId, IncarnationId};
use std::collections::BTreeSet;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn store(path: &std::path::Path) -> Result<Store> {
    Store::open(
        path,
        Policy {
            classes: [Budget {
                rows: 256,
                bytes: 1_048_576,
            }; CLASSES],
            total_bytes: 8_388_608,
            detail_age_ms: 1000,
            physical_reservation_max_ms: 1000,
            review_age_ms: 500,
            review_per_source: Budget {
                rows: 128,
                bytes: 1_048_576,
            },
            batch_rows: 128,
        },
    )
}

fn resource_row(target: AssetRef, kind: wire::AssetKind) -> Properties {
    let mut row = resource_props(target);
    row.extend(props([
        ("kind", Value::Int(kind as i64)),
        ("adoption", Value::Int(wire::Adoption::Adopted as i64)),
        ("revision", Value::Int(1)),
    ]));
    row
}

fn resources<const N: usize>(store: &Store, kinds: [wire::AssetKind; N]) -> Result<[AssetRef; N]> {
    let mut tx = store.begin()?;
    let mut created = Vec::with_capacity(N);
    for kind in kinds {
        let target = AssetRef {
            asset: AssetId::generate(),
            incarnation: IncarnationId::generate(),
        };
        tx.save_resource(target, resource_row(target, kind), None)?;
        created.push(target);
    }
    tx.commit()?;
    created.try_into().map_err(|_| Error::Corrupt)
}

fn link(kind: R, from: AssetRef, to: AssetRef) -> Link {
    Link {
        id: RelationId::generate(),
        kind,
        from,
        to,
        revision: 1,
        authority: "authority".into(),
        actor: None,
    }
}

fn put(store: &Store, next: &Link, old: Option<&Link>) -> Result<bool> {
    let mut tx = store.begin()?;
    let changed = tx.put_link(next, old)?;
    tx.commit()?;
    Ok(changed)
}

fn found(store: &Store, id: RelationId) -> Result<Option<Link>> {
    store.begin()?.link(id)
}

fn ids(links: &[Link]) -> BTreeSet<RelationId> {
    links.iter().map(|link| link.id).collect()
}

// A gap or a repeated name would store one kind of relation as another.
#[test]
fn every_kind_has_its_own_relationship_type() {
    let mut names = BTreeSet::new();
    for (index, kind) in KINDS.into_iter().enumerate() {
        assert_eq!(kind as usize, index + 1);
        let name = edge(kind).expect("a delivered kind has a type");
        assert!(names.insert(name));
        let read = kind_of(&props([("edge", text(name))]), "edge");
        assert!(matches!(read, Ok(read) if read == kind), "{name}");
    }
    assert!(
        R::try_from(KINDS.len() as i32 + 1).is_err(),
        "a delivered kind has no type"
    );
    assert!(matches!(edge_pattern(R::Unspecified), Err(Error::Invalid)));
    for row in [
        props([("edge", text("OTHER"))]),
        props([("edge", Value::Int(1))]),
        Properties::new(),
    ] {
        assert!(matches!(kind_of(&row, "edge"), Err(Error::Corrupt)));
    }
}

// What a correction keeps of a relation must restore exactly that relation.
#[test]
fn kept_facts_read_back_as_the_same_relation() -> TestResult {
    let end = || AssetRef {
        asset: AssetId::generate(),
        incarnation: IncarnationId::generate(),
    };
    let mut relation = link(R::InstalledIn, end(), end());
    for actor in [None, Some("engineer".to_owned())] {
        relation.actor = actor;
        assert_eq!(Link::read(&relation.facts()?)?, relation);
    }
    for damaged in ["relation_id", "edge", "incarnation", "to_id", "revision"] {
        let mut row = relation.facts()?;
        row.insert(damaged.into(), Value::Bool(true));
        assert!(matches!(Link::read(&row), Err(Error::Corrupt)), "{damaged}");
    }
    Ok(())
}

// A relation keeps its identity while it changes in place, moves, turns round and is
// removed; its neighbour between the same resources is not touched by any of it, and
// the inventory is charged for exactly what is left.
#[test]
fn a_relation_changes_moves_and_goes_without_its_parallel() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let [service, first, second] = resources(
        &store,
        [
            wire::AssetKind::Service,
            wire::AssetKind::Device,
            wire::AssetKind::Device,
        ],
    )?;
    let empty = store.usage()?;
    let parallel = link(R::DependsOn, service, first);
    put(&store, &parallel, None)?;
    let single = store.usage()?;
    let mut current = link(R::DependsOn, service, first);
    assert!(put(&store, &current, None)?);

    let changes: [fn(&mut Link, AssetRef); 6] = [
        |link, _| link.revision = 2,
        |link, _| link.authority = "other".into(),
        |link, _| link.actor = Some("engineer".into()),
        |link, _| link.actor = None,
        |link, second| link.to = second,
        |link, _| std::mem::swap(&mut link.from, &mut link.to),
    ];
    for change in changes {
        let old = current.clone();
        change(&mut current, second);
        assert!(put(&store, &current, Some(&old))?);
        assert_eq!(found(&store, current.id)?.as_ref(), Some(&current));
        assert_eq!(found(&store, parallel.id)?.as_ref(), Some(&parallel));
    }
    let tx = store.begin()?;
    assert_eq!(tx.links_of(first, 8)?, std::slice::from_ref(&parallel));
    assert_eq!(tx.links_of(second, 8)?, std::slice::from_ref(&current));
    assert_eq!(tx.links_of(service, 8)?.len(), 2);
    drop(tx);

    let before = store.usage()?;
    assert!(!put(&store, &current, Some(&current.clone()))?);
    let mut tx = store.begin()?;
    tx.delete_link(&current)?;
    assert_eq!(tx.link(current.id)?, None);
    drop(tx);
    assert_eq!(
        store.usage()?,
        before,
        "an abandoned removal changes nothing"
    );
    assert_eq!(found(&store, current.id)?.as_ref(), Some(&current));
    drop(store);

    let store = self::store(dir.path())?;
    assert_eq!(found(&store, current.id)?.as_ref(), Some(&current));
    for (relation, left) in [(&current, &single), (&parallel, &empty)] {
        let mut tx = store.begin()?;
        tx.delete_link(relation)?;
        tx.commit()?;
        assert_eq!(found(&store, relation.id)?, None);
        let usage = store.usage()?;
        assert_eq!((usage.rows, usage.bytes), (left.rows, left.bytes));
    }
    assert!(!store.begin()?.is_linked(service)?);
    Ok(())
}

// The engine keeps an identity distinct between one pair only. Whoever loses the race
// for an identity between two pairs must leave nothing behind.
#[test]
fn one_identity_has_one_winner_between_two_pairs() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let ends = resources(&store, [wire::AssetKind::Device; 4])?;
    let id = RelationId::generate();
    let rivals = [(0, 1), (2, 3)].map(|(from, to)| Link {
        id,
        ..link(R::DependsOn, ends[from], ends[to])
    });
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let workers = rivals.each_ref().map(|rival| {
            let (store, barrier) = (&store, &barrier);
            scope.spawn(move || {
                let mut tx = store.begin()?;
                let free = tx.link(rival.id)?.is_none();
                barrier.wait();
                if !free {
                    return Err(Error::Conflict);
                }
                tx.put_link(rival, None)?;
                tx.commit()
            })
        });
        workers.map(|worker| worker.join().expect("test worker").map(|_| ()))
    });
    let winner = match &results {
        [Ok(()), Err(Error::Conflict)] => 0,
        [Err(Error::Conflict), Ok(())] => 1,
        _ => panic!("one winner is expected: {results:?}"),
    };
    drop(store);
    let store = self::store(dir.path())?;
    assert_eq!(found(&store, id)?.as_ref(), Some(&rivals[winner]));
    let tx = store.begin()?;
    for end in [rivals[1 - winner].from, rivals[1 - winner].to] {
        assert!(!tx.is_linked(end)?);
    }
    drop(tx);
    assert!(matches!(
        put(&store, &rivals[1 - winner], None),
        Err(Error::Conflict)
    ));
    Ok(())
}

// An identifier that names a later resource must not receive what was decided about
// the earlier one, neither as a new relation nor when a correction puts one back.
#[test]
fn a_relation_is_refused_for_an_earlier_incarnation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let [service, device] = resources(&store, [wire::AssetKind::Service, wire::AssetKind::Device])?;
    let relation = link(R::DependsOn, service, device);
    put(&store, &relation, None)?;
    let replaced = AssetRef {
        incarnation: IncarnationId::generate(),
        ..device
    };

    // The engine keeps a resource for as long as a relation holds it.
    let mut tx = store.begin()?;
    let row = tx.resource(device.asset)?.ok_or("device")?;
    assert!(
        tx.remove_resource(device, &row)
            .and_then(|()| tx.commit())
            .is_err()
    );

    let mut tx = store.begin()?;
    tx.delete_link(&relation)?;
    tx.remove_resource(device, &row)?;
    tx.save_resource(
        replaced,
        resource_row(replaced, wire::AssetKind::Device),
        None,
    )?;
    assert!(matches!(
        tx.save_rebound_relation(&relation.wire(), &relation, "engineer", 2),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        tx.save_typed_relation(&relation.wire(), None, "engineer", 2),
        Err(Error::Conflict)
    ));
    let current = Link {
        to: replaced,
        ..relation.clone()
    };
    tx.save_rebound_relation(&current.wire(), &relation, "engineer", 2)?;
    // The relation that stands now is not the one the earlier reference describes.
    assert!(matches!(
        tx.remove_binding_relation(&relation.wire(), "engineer", 3),
        Err(Error::Conflict)
    ));
    tx.commit()?;
    let stored = found(&store, relation.id)?.ok_or("relation")?;
    assert_eq!((stored.to, stored.revision), (replaced, 2));
    Ok(())
}

// Both directions make one ordered page: none lost at a boundary, none repeated, and
// a caller that admits one direction learns nothing about the other.
#[test]
fn adjacent_pages_merge_both_directions_in_order() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let [center, peers @ ..] = resources(&store, [wire::AssetKind::Device; 4])?;
    let mut tx = store.begin()?;
    let mut outgoing = BTreeSet::new();
    let mut incoming = BTreeSet::new();
    for peer in peers {
        for kind in [R::DependsOn, R::ConnectedTo] {
            let to = link(kind, center, peer);
            let from = link(kind, peer, center);
            tx.put_link(&to, None)?;
            tx.put_link(&from, None)?;
            if kind == R::DependsOn {
                outgoing.insert(to.id);
                incoming.insert(from.id);
            }
        }
    }
    tx.commit()?;

    let tx = store.begin()?;
    let read = |conditions: [bool; 2], most: usize| -> Result<Vec<RelationId>> {
        let mut after = String::new();
        let mut read = Vec::new();
        loop {
            let page = tx.adjacent(
                center,
                &[R::DependsOn],
                conditions.map(|admitted| admitted.then(|| "true".into())),
                "{asset_id:a.asset_id, incarnation:a.incarnation}",
                &HashMap::new(),
                (&after, most),
            )?;
            for (link, far) in &page {
                let other = if link.from == center {
                    link.to
                } else {
                    link.from
                };
                assert_eq!(string(far, "asset_id")?, other.asset.to_string());
                read.push(link.id);
            }
            match page.last() {
                Some((last, _)) if page.len() == most => after = last.id.to_string(),
                _ => return Ok(read),
            }
        }
    };
    let all: Vec<_> = outgoing.union(&incoming).copied().collect();
    for most in [1, 2, 4, 6, 7] {
        assert_eq!(read([true, true], most)?, all, "pages of {most}");
    }
    assert_eq!(read([true, false], 2)?, Vec::from_iter(outgoing));
    assert_eq!(read([false, true], 2)?, Vec::from_iter(incoming));
    assert!(read([false, false], 2)?.is_empty());

    assert_eq!(ids(&tx.links_of(center, 12)?).len(), 12);
    assert!(matches!(tx.links_of(center, 11), Err(Error::Limit)));
    assert!(matches!(tx.links_of(center, 5), Err(Error::Limit)));
    for (from, to) in [(center, peers[0]), (peers[0], center)] {
        let between = tx
            .link_between(from, to, R::DependsOn)?
            .ok_or("relation between")?;
        assert_eq!((between.from, between.to), (from, to));
    }
    assert_eq!(tx.link_between(peers[0], peers[1], R::DependsOn)?, None);
    assert_eq!(tx.link_between(center, peers[0], R::Uses)?, None);
    Ok(())
}
