//! Lists inside a chosen scope: a rack, a server or several of them.
use super::browse::{browse_all, browsed_ids, counted_ids};
use super::projections::child;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn devices_of(roots: &[&wire::AssetRef]) -> api::Query {
    api::Query {
        roots: roots.iter().map(|root| (*root).clone()).collect(),
        kinds: vec![K::Device as i32],
        ..query()
    }
}

fn ids(targets: &[wire::AssetRef]) -> Vec<String> {
    let ids = targets.iter().map(|target| target.asset_id.clone());
    ids.collect()
}

// A small scope is read through the keys of its members. Neither its count nor any page or
// filter of it may walk the inventory around it, which has nothing to do with the question.
#[test]
fn a_small_scope_never_walks_the_inventory_around_it() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let other = create(&store, &actor, K::Rack, "R08")?;
    let names = (0..7).map(|index| format!("edge {index}"));
    let members = create_many(&store, &actor, Some(&rack), K::Device, names, "")?;
    let names = (0..200).map(|index| format!("edge far {index}"));
    create_many(&store, &actor, Some(&other), K::Device, names, "")?;
    let members = ids(&members);

    static READS: AtomicUsize = AtomicUsize::new(0);
    store.set_diagnostic_query_check(|db, statement| {
        if statement.contains("(a:OmAsset") {
            let plan = db.explain_plan(statement, None).expect("plan").explain();
            assert!(!plan.contains("NodeScan(a:OmAsset"), "{statement}\n{plan}");
            READS.fetch_add(1, Ordering::Relaxed);
        }
    });
    let before = store.usage()?;
    let scope = devices_of(&[&rack]);
    let named = api::Predicate {
        field: "name".into(),
        value: Some(text_field("name", "edge 3")),
        ..Default::default()
    };
    for (query, expected) in [
        (scope.clone(), &members[..]),
        (
            api::Query {
                search: "EDGE".into(),
                ..scope.clone()
            },
            &members[..],
        ),
        (
            api::Query {
                search: "far".into(),
                ..scope.clone()
            },
            &[],
        ),
        (
            api::Query {
                search: members[2].clone(),
                ..scope.clone()
            },
            &members[2..3],
        ),
        (
            api::Query {
                predicates: vec![named],
                ..scope.clone()
            },
            &members[3..4],
        ),
        (
            // All of them are placed in the rack.
            api::Query {
                unplaced: true,
                ..scope.clone()
            },
            &[],
        ),
    ] {
        for limit in [2, 25] {
            let query = api::Query {
                limit,
                ..query.clone()
            };
            assert_eq!(counted_ids(&store, &actor, &query)?, expected, "{query:?}");
            let browsed = browsed_ids(&browse_all(&store, &actor, &query)?);
            assert_eq!(browsed, expected, "{query:?}");
        }
    }
    assert!(READS.load(Ordering::Relaxed) > 0, "no read was checked");
    assert_eq!(store.usage()?, before, "reading must not write");
    Ok(())
}

// Roots that lie inside each other give each member once. Equal names keep one order over
// all pages in both directions, and the count agrees with them.
#[test]
fn overlapping_roots_list_each_member_once_in_order() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let site = create(&store, &actor, K::Site, "Site")?;
    let rack = child(&store, &actor, &site, K::Rack, "R07")?;
    let loose = create(&store, &actor, K::Device, "edge")?;
    let mut members = vec![loose.asset_id.clone()];
    for _ in 0..4 {
        members.push(child(&store, &actor, &rack, K::Device, "edge")?.asset_id);
    }
    let host = child(&store, &actor, &rack, K::Device, "alpha")?;
    create(&store, &actor, K::Device, "edge")?;
    // Equal names follow their identity, in either direction.
    members.sort_unstable();
    let roots = [&site, &rack, &host, &loose];
    for (descending, place) in [(false, 0), (true, members.len())] {
        let mut expected = members.clone();
        expected.insert(place, host.asset_id.clone());
        for limit in [1, 2, 3, 25] {
            let query = api::Query {
                descending,
                limit,
                ..devices_of(&roots)
            };
            assert_eq!(counted_ids(&store, &actor, &query)?, expected);
            let browsed = browsed_ids(&browse_all(&store, &actor, &query)?);
            assert_eq!(browsed, expected);
        }
    }
    // A scope without the wanted kind is an empty page with a count of zero.
    let none = api::Query {
        kinds: vec![K::Cable as i32],
        ..devices_of(&roots)
    };
    assert_eq!(counted_ids(&store, &actor, &none)?, Vec::<String>::new());
    Ok(())
}

// What the reader may not see is absent from the count as well, and a hidden root is
// refused rather than read as an empty scope.
#[test]
fn a_scope_counts_only_what_its_reader_may_see() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let names = (0..6).map(|index| format!("edge {index}"));
    let members = create_many(&store, &actor, Some(&rack), K::Device, names, "")?;
    let mut reader = operator();
    let seen = [&rack, &members[1], &members[4]];
    reader.grants[0].scope = Scope::Targets(
        seen.into_iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    for search in ["", "edge"] {
        let query = api::Query {
            search: search.into(),
            limit: 1,
            ..devices_of(&[&rack])
        };
        let expected = [&members[1], &members[4]].map(|target| target.asset_id.clone());
        assert_eq!(counted_ids(&store, &reader, &query)?, expected);
    }
    reader.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&members[1])?]);
    let refused = counted_ids(&store, &reader, &devices_of(&[&rack]));
    assert!(matches!(refused, Err(Error::Denied)), "{refused:?}");
    Ok(())
}
