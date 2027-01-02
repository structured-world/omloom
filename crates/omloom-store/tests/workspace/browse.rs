//! Uncounted continuation used by the navigator, compared with the counted pages.
use super::physical::{install_component, position_fixture};
use super::projections::child;
use super::software::link;
use super::*;
use api::{reply::Result as Reply, request::Command};
use std::{
    collections::{BTreeMap, BTreeSet},
    slice::from_ref,
    sync::atomic::{AtomicI64, Ordering},
};

fn browse_after(
    store: &Store,
    actor: &Context,
    query: api::Query,
    after: Option<api::ShownResource>,
) -> Result<api::BrowsePage, Error> {
    let browse = api::Browse {
        query: Some(query),
        after,
        scope: None,
    };
    browse_page(store, actor, browse)
}

fn browse_page(
    store: &Store,
    actor: &Context,
    browse: api::Browse,
) -> Result<api::BrowsePage, Error> {
    match call(store, actor, Command::Browse(browse))? {
        Reply::BrowsePage(page) => Ok(page),
        _ => Err(Error::Corrupt),
    }
}

fn browse(store: &Store, actor: &Context, query: api::Query) -> Result<api::BrowsePage, Error> {
    browse_after(store, actor, query, None)
}

fn shown(item: &api::Item) -> api::ShownResource {
    api::ShownResource {
        target: item.target.clone(),
        revision: item.revision,
    }
}

fn last_shown(page: &api::BrowsePage) -> Option<api::ShownResource> {
    page.items.last().map(shown)
}

/// Every page of a query, following continuations until the end.
pub(super) fn browse_all(
    store: &Store,
    actor: &Context,
    query: &api::Query,
) -> Result<Vec<api::BrowsePage>, Error> {
    let mut pages: Vec<api::BrowsePage> = Vec::new();
    loop {
        let after = pages.last().and_then(last_shown);
        let page = browse_after(store, actor, query.clone(), after)?;
        let more = page.more;
        pages.push(page);
        assert!(pages.len() < 1_000, "continuation must advance");
        if !more {
            return Ok(pages);
        }
    }
}

pub(super) fn browsed_ids(pages: &[api::BrowsePage]) -> Vec<String> {
    let targets = pages.iter().flat_map(|page| &page.items);
    targets
        .map(|item| item.target.as_ref().expect("target").asset_id.clone())
        .collect()
}

/// The same selection in the same order as the exact table pages report it.
pub(super) fn counted_ids(
    store: &Store,
    actor: &Context,
    query: &api::Query,
) -> Result<Vec<String>, Error> {
    let mut query = query.clone();
    let mut ids = Vec::new();
    loop {
        let Reply::Page(page) = call(store, actor, Command::Query(query.clone()))? else {
            return Err(Error::Corrupt);
        };
        ids.extend(
            page.items
                .iter()
                .map(|item| item.target.as_ref().expect("target").asset_id.clone()),
        );
        query.cursor = page.next;
        if query.cursor.is_none() {
            assert_eq!(page.total, ids.len() as u64);
            return Ok(ids);
        }
    }
}

// Equal and missing names at a page boundary must neither repeat nor skip a row,
// in either direction and for every page size that can split the ties.
#[test]
fn browsing_splits_equal_and_missing_names_without_loss() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    for name in ["edge", "Edge", "edge", "alpha", "omega", "Ячейка", "a:b"] {
        child(&store, &actor, &rack, K::Device, name)?;
    }
    for _ in 0..3 {
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                parent: Some(rack.clone()),
                kind: K::Device as i32,
                changes: vec![text_field("description", "not named yet")],
                ..Default::default()
            }),
        )?;
    }
    let before = store.usage()?;
    for level in [Some(rack), None] {
        for sort in ["name", "kind"] {
            for descending in [false, true] {
                for limit in [1, 2, 3, 20] {
                    let query = api::Query {
                        level_only: level.is_some(),
                        focus: level.clone(),
                        sort: sort.into(),
                        descending,
                        limit,
                        ..query()
                    };
                    let pages = browse_all(&store, &actor, &query)?;
                    assert_eq!(
                        browsed_ids(&pages),
                        counted_ids(&store, &actor, &query)?,
                        "{sort} descending={descending} limit={limit}"
                    );
                    assert!(pages.iter().all(|page| !page.items.is_empty()));
                }
            }
        }
    }
    assert_eq!(store.usage()?, before, "browsing must not write");
    Ok(())
}

// A page dropped from memory is read again from its own place, without replaying the
// pages before it, also after somebody else changed the level meanwhile.
#[test]
fn a_far_page_is_read_again_from_its_own_place() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    for index in 0..12 {
        child(
            &store,
            &actor,
            &rack,
            K::Device,
            &format!("edge {index:02}"),
        )?;
    }
    let query = api::Query {
        level_only: true,
        focus: Some(rack.clone()),
        limit: 2,
        ..query()
    };
    let pages = browse_all(&store, &actor, &query)?;
    assert_eq!(pages.len(), 6);
    assert!(!pages[5].more, "a full last page ends the level");
    let place = last_shown(&pages[3]);
    let again = browse_after(&store, &actor, query.clone(), place.clone())?;
    assert_eq!(again, pages[4]);

    child(&store, &actor, &rack, K::Device, "edge 00 earlier")?;
    let inserted = child(&store, &actor, &rack, K::Device, "edge 07 later")?;
    let changed = browse_after(&store, &actor, query, place)?;
    assert!(changed.revision > again.revision);
    let shown = browsed_ids(from_ref(&changed));
    assert_eq!(shown[0], inserted.asset_id, "the new neighbour appears");
    assert_eq!(shown[1], browsed_ids(from_ref(&again))[0]);
    Ok(())
}

// Navigator levels keep the typed ownership rules, including hidden parents: a hidden
// owner neither removes a permitted component from the top nor appears itself.
#[test]
fn browsed_levels_follow_permitted_ownership() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let site = create(&store, &actor, K::Site, "Site")?;
    let rack = child(&store, &actor, &site, K::Rack, "R07")?;
    let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let port = child(&store, &actor, &host, K::Port, "31")?;
    let loose = create(&store, &actor, K::Device, "unplaced")?;
    let level = |focus: Option<&wire::AssetRef>| api::Query {
        view: api::View::Hardware as i32,
        level_only: true,
        focus: focus.cloned(),
        ..query()
    };
    let read = |actor: &Context, focus| -> Result<Vec<String>, Error> {
        Ok(browsed_ids(&browse_all(&store, actor, &level(focus))?))
    };
    assert_eq!(
        read(&actor, None)?,
        [&site, &loose].map(|t| t.asset_id.clone())
    );
    assert_eq!(read(&actor, Some(&site))?, from_ref(&rack.asset_id));
    assert_eq!(read(&actor, Some(&host))?, from_ref(&port.asset_id));
    assert_eq!(read(&actor, Some(&port))?, Vec::<String>::new());

    let mut restricted = operator();
    restricted.grants[0].scope =
        Scope::Targets(vec![AssetRef::try_from(&host)?, AssetRef::try_from(&port)?]);
    assert_eq!(read(&restricted, None)?, from_ref(&host.asset_id));
    assert_eq!(read(&restricted, Some(&host))?, from_ref(&port.asset_id));
    assert!(matches!(read(&restricted, Some(&rack)), Err(Error::Denied)));
    Ok(())
}

// The tree needs one extra key to say there is another page. A broad text search returns no
// more than that to the store, and neither does a rack, however wide. The top level sorts
// its resources once, because the database would sort all of them again for a next portion.
#[test]
fn navigator_pages_read_a_bounded_number_of_keys() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    for index in 0..7 {
        create(&store, &actor, K::Rack, &format!("R{index:02}"))?;
        child(&store, &actor, &rack, K::Device, &format!("edge-{index}"))?;
    }
    // Most resources are in racks that do not matter here, as in any real inventory.
    let other = create(&store, &actor, K::Rack, "R99")?;
    let hosts = (0..300).map(|index| format!("host-{index}"));
    create_many(&store, &actor, Some(&other), K::Device, hosts, "")?;
    static PORTION: AtomicI64 = AtomicI64::new(0);
    let before = store.usage()?;
    store.set_diagnostic_query_inputs_check(|statement, parameters| {
        assert!(
            !statement.contains("(s:OmCustomValue")
                && !statement.contains("count(DISTINCT a.asset_id)")
                && !statement.contains("local_ip"),
            "unexpected population read: {statement}"
        );
        if statement.contains(" AS ordering") && !statement.contains("a.revision=") {
            assert!(statement.contains("LIMIT $limit"), "{statement}");
            let bound = parameters
                .and_then(|p| p.get("limit"))
                .and_then(|v| v.as_int());
            let offset = parameters
                .and_then(|p| p.get("offset"))
                .and_then(|v| v.as_int());
            assert_eq!(offset, Some(0), "{statement}");
            assert_eq!(bound, Some(PORTION.load(Ordering::Relaxed)), "{statement}");
        }
    });
    // The navigator omits local addresses, without joining a network row to every
    // resource of the level for it.
    for omit_host_local in [false, true] {
        for (focus, search, limit, expected, portion) in [
            (None, "", 2, 9, 16_384),
            (Some(&other), "", 25, 300, 26),
            (Some(&rack), "", 2, 7, 3),
            (None, "edge", 2, 7, 3),
        ] {
            PORTION.store(portion, Ordering::Relaxed);
            let query = api::Query {
                level_only: search.is_empty(),
                focus: focus.cloned(),
                search: search.into(),
                omit_host_local,
                include_context: true,
                limit,
                ..query()
            };
            let pages = browse_all(&store, &actor, &query)?;
            assert_eq!(browsed_ids(&pages).len(), expected);
            assert!(pages[0].more);
            assert!(!pages.last().unwrap().more);
        }
    }
    assert_eq!(before, store.usage()?);
    Ok(())
}

// Hundreds of placed devices and local addresses sort before, between and after the few
// resources that start the hierarchy, and loose devices before those of the rack. Whole
// portions without a resource of the level must neither end it early nor lose or repeat
// one at their edges.
#[test]
fn a_sparse_level_is_found_across_portions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    store.set_diagnostic_level_portion(60);
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "m rack")?;
    let first = (0..300).map(|index| format!("a{index:03}"));
    create_many(&store, &actor, Some(&rack), K::Device, first, "")?;
    for index in 0..20 {
        create(&store, &actor, K::Device, &format!("a{index:03} loose"))?;
        child(&store, &actor, &rack, K::Device, &format!("z{index:03}"))?;
        for network in ["127.0.0", "192.0.2"] {
            let address = api::Address {
                address: Some(format!("{network}.{}", index + 1)),
                ..Default::default()
            };
            call(&store, &actor, Command::Address(address))?;
        }
    }
    // A rack, 20 loose devices and 20 LAN addresses are on top.
    for (focus, limit, expected) in [(None, 15, 41), (Some(&rack), 100, 320)] {
        for descending in [false, true] {
            let query = api::Query {
                level_only: true,
                focus: focus.cloned(),
                omit_host_local: true,
                descending,
                limit,
                ..query()
            };
            let ids = browsed_ids(&browse_all(&store, &actor, &query)?);
            assert_eq!(ids.len(), expected);
            assert_eq!(ids, counted_ids(&store, &actor, &query)?);
        }
    }
    Ok(())
}

// A few loose devices among many placed ones, with the same names on both sides of every
// page edge. The children of one wide rack are dropped together once it is found, and those
// of many racks by reading all relations. A rack the caller may not see hides nothing.
#[test]
fn placed_resources_are_dropped_together_from_the_top_level() -> TestResult {
    use coordinode_core::graph::types::Value;
    static SORTED: AtomicI64 = AtomicI64::new(0);
    static FOLLOWED: AtomicI64 = AtomicI64::new(0);
    static SCANNED: AtomicI64 = AtomicI64::new(0);
    static MOST_ENDS: AtomicI64 = AtomicI64::new(0);
    let actor = operator();
    for (racks, held, wide) in [(1, 1_320, true), (15, 90, false)] {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(dir.path(), policy())?;
        let withheld = create(&store, &actor, K::Rack, "a withheld")?;
        let names = (0..6).map(|index| format!("edge {:02}", index / 2));
        create_many(
            &store,
            &actor,
            Some(&withheld),
            K::Device,
            names.clone(),
            "",
        )?;
        create_many(&store, &actor, None, K::Device, names, "")?;
        for number in 0..racks {
            let rack = create(&store, &actor, K::Rack, &format!("z{number}"))?;
            // Names follow the racks, so the first resources name only a few of them.
            let names = (0..held).map(|index| {
                let order = if wide {
                    index % 20
                } else {
                    number * 20 / racks
                };
                format!("edge {order:02}")
            });
            create_many(&store, &actor, Some(&rack), K::Device, names, "")?;
        }
        store.set_diagnostic_query_inputs_check(|statement, parameters| {
            if statement.contains(" AS readable") && statement.contains("ORDER BY") {
                SORTED.fetch_add(1, Ordering::Relaxed);
            }
            if statement.starts_with("MATCH (s:OmAsset)-[r:") {
                SCANNED.fetch_add(1, Ordering::Relaxed);
            }
            if statement.contains("MATCH (n:OmAsset {asset_id:end_asset})") {
                FOLLOWED.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(Value::Array(ends)) = parameters.and_then(|p| p.get("ends")) {
                let most = MOST_ENDS.load(Ordering::Relaxed);
                assert!(
                    ends.len() as i64 <= most,
                    "{} ends: {statement}",
                    ends.len()
                );
            }
        });
        MOST_ENDS.store(if wide { 256 } else { 1_024 }, Ordering::Relaxed);
        let level = |limit, descending| api::Query {
            level_only: true,
            descending,
            limit,
            ..query()
        };
        let before = store.usage()?;
        for descending in [false, true] {
            SORTED.store(0, Ordering::Relaxed);
            FOLLOWED.store(0, Ordering::Relaxed);
            SCANNED.store(0, Ordering::Relaxed);
            let pages = browse_all(&store, &actor, &level(5, descending))?;
            assert_eq!(SORTED.load(Ordering::Relaxed), pages.len() as i64);
            assert!(FOLLOWED.load(Ordering::Relaxed) > 0);
            assert_eq!(SCANNED.load(Ordering::Relaxed) > 0, !wide);
            let ids = browsed_ids(&pages);
            assert_eq!(ids.len(), racks + 7);
            assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
            let whole = level(100, descending);
            assert_eq!(ids, counted_ids(&store, &actor, &whole)?);
            // An owner found in one portion still claims its children in the next ones.
            store.set_diagnostic_level_portion(600);
            assert_eq!(ids, browsed_ids(&browse_all(&store, &actor, &whole)?));
            store.set_diagnostic_level_portion(16_384);
        }

        let everything = api::Query {
            limit: 100,
            ..query()
        };
        let mut visible = Vec::new();
        for page in browse_all(&store, &actor, &everything)? {
            for item in page.items {
                let target = item.target.expect("target");
                if target != withheld {
                    visible.push(AssetRef::try_from(&target)?);
                }
            }
        }
        let mut restricted = operator();
        restricted.grants[0].scope = Scope::Targets(visible);
        for descending in [false, true] {
            let level = level(5, descending);
            let ids = browsed_ids(&browse_all(&store, &restricted, &level)?);
            assert_eq!(ids.len(), racks + 12);
            assert_eq!(ids, counted_ids(&store, &restricted, &level)?);
        }
        assert_eq!(before, store.usage()?);
    }
    Ok(())
}

// Chosen owners can hold each other and the same resources through either direction of a
// relation. Each belongs to their common level once, on whichever page it falls.
#[test]
fn a_level_of_several_owners_lists_each_child_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let position = position_fixture(
        &store,
        &actor,
        host.clone(),
        "slot-1",
        api::PhysicalComponentKind::LineCard,
    )?;
    let card = create(&store, &actor, K::PhysicalComponent, "LC-01")?;
    install_component(&store, &actor, position.clone(), card.clone())?;
    for port in 0..5 {
        child(&store, &actor, &card, K::Port, &format!("card {port}"))?;
        child(&store, &actor, &host, K::Port, &format!("host {port}"))?;
    }
    let level = |limit| api::Query {
        level_only: true,
        roots: vec![rack.clone(), host.clone(), position.clone(), card.clone()],
        limit,
        ..query()
    };
    let compare = |expected: usize| -> TestResult {
        for limit in [1, 3, 20] {
            let ids = browsed_ids(&browse_all(&store, &actor, &level(limit))?);
            assert_eq!(ids.len(), expected);
            assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), expected);
            assert_eq!(ids, counted_ids(&store, &actor, &level(limit))?);
        }
        Ok(())
    };
    compare(13)?;
    // Among many others these owners are read through their own relations instead.
    let others = (0..150).map(|index| format!("other {index}"));
    create_many(&store, &actor, None, K::Device, others, "")?;
    compare(13)?;

    // A service is contained in its installation and runs on a guest, so the relations of
    // the two chosen owners name it from both sides.
    let guest = create(&store, &actor, K::VirtualMachine, "web-1")?;
    let system = child(&store, &actor, &host, K::SoftwareInstallation, "nginx")?;
    let service = child(&store, &actor, &system, K::Service, "https")?;
    link(&store, &service, &guest, wire::RelationKind::RunsOn)?;
    for limit in [1, 2, 20] {
        let shared = api::Query {
            level_only: true,
            roots: vec![system.clone(), guest.clone()],
            limit,
            ..query()
        };
        let pages = browse_all(&store, &actor, &shared)?;
        assert_eq!(browsed_ids(&pages), from_ref(&service.asset_id));
        assert_eq!(
            pages.len(),
            1,
            "one shared child does not promise another page"
        );
        assert_eq!(counted_ids(&store, &actor, &shared)?, browsed_ids(&pages));
    }
    Ok(())
}

/// Runs each of the services on all of the hosts, without a command for every relation.
#[cfg(feature = "diagnostics")]
fn run_everywhere(
    store: &Store,
    services: &[wire::AssetRef],
    hosts: &[wire::AssetRef],
) -> TestResult {
    use coordinode_core::graph::types::Value;
    use omloom_contracts::ids::RelationId;
    for service in services {
        let rows = hosts
            .iter()
            .map(|host| {
                let id = Value::String(RelationId::generate().to_string());
                let host = Value::String(host.asset_id.clone());
                Value::Map([("id".into(), id), ("host".into(), host)].into())
            })
            .collect();
        let values = [
            ("service".into(), Value::String(service.asset_id.clone())),
            ("rows".into(), Value::Array(rows)),
        ];
        store.diagnostic_database().execute_cypher_shared(
            "MATCH (s:OmAsset {asset_id:$service}) UNWIND $rows AS row MATCH (h:OmAsset {asset_id:row.host}) CREATE (s)-[:RUNS_ON {relation_id:row.id, revision:1, authority:'fixture'}]->(h)",
            Some(values.into_iter().collect()),
            None,
            None,
            None,
        )?;
    }
    Ok(())
}

// The ways up from all results together can be longer than one reading of them may be, while
// those of each result are not. The page still comes, and tells what is outside.
#[cfg(feature = "diagnostics")]
#[test]
fn results_with_many_owners_are_compared_with_the_scope() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let services = (0..20).map(|index| format!("ledger {index:02}"));
    let services = create_many(&store, &actor, None, K::Service, services, "")?;
    let hosts = (0..105).map(|index| format!("host {index:03}"));
    let hosts = create_many(&store, &actor, Some(&rack), K::Device, hosts, "")?;
    run_everywhere(&store, &services, &hosts)?;
    let spare = create(&store, &actor, K::Service, "ledger spare")?;
    // Hosts without a readable name are left out of the contexts, but still lead to the rack.
    let named = |kinds, read| Grant {
        scope: Scope::Kinds(kinds),
        read,
        write: Fields::Selected(Vec::new()),
        writable: false,
    };
    let actor = Context {
        grants: vec![
            named(vec![K::Rack, K::Service], Fields::All),
            named(vec![K::Device], Fields::Selected(vec!["relations".into()])),
        ],
        ..actor
    };
    let browse = api::Browse {
        query: Some(api::Query {
            search: "ledger".into(),
            include_context: true,
            limit: 25,
            ..query()
        }),
        after: None,
        scope: Some(Box::new(api::WorkingScope {
            roots: vec![rack],
            network: None,
        })),
    };
    let page = browse_page(&store, &actor, browse)?;
    assert_eq!(page.items.len(), 21);
    assert_eq!(outside_ids(&page), BTreeSet::from([spare.asset_id]));
    Ok(())
}

// One result can have as many ways up as its own context may show. A scope must neither refuse
// it in the search nor keep it from being opened.
#[cfg(feature = "diagnostics")]
#[test]
fn a_result_of_a_thousand_owners_is_compared_with_the_scope_and_opens() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let elsewhere = create(&store, &actor, K::Rack, "R08")?;
    let service = create(&store, &actor, K::Service, "ledger")?;
    let hosts = (0..1_025).map(|index| format!("host {index:04}"));
    let hosts = create_many(&store, &actor, Some(&rack), K::Device, hosts, "")?;
    run_everywhere(&store, from_ref(&service), &hosts)?;
    let found = |scope: Option<&wire::AssetRef>| {
        let browse = api::Browse {
            query: Some(api::Query {
                search: "ledger".into(),
                include_context: true,
                ..query()
            }),
            after: None,
            scope: scope.map(|root| {
                Box::new(api::WorkingScope {
                    roots: vec![root.clone()],
                    network: None,
                })
            }),
        };
        browse_page(&store, &actor, browse)
    };
    assert_eq!(found(None)?.items.len(), 1);
    assert_eq!(
        outside_ids(&found(Some(&elsewhere))?),
        BTreeSet::from([service.asset_id.clone()])
    );
    assert_eq!(outside_ids(&found(Some(&rack))?), BTreeSet::new());

    let reply = store.workspace(
        &actor,
        api::Request {
            command: Some(Command::Read(api::Read {
                target: Some(service.clone()),
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                roots: vec![rack],
                ..Default::default()
            }),
        },
        100,
    )?;
    let Some(Reply::Detail(detail)) = reply.result else {
        panic!("detail");
    };
    assert_eq!(detail.item.and_then(|item| item.target), Some(service));
    Ok(())
}

// A text can match several fields of one resource. That makes it neither two resources nor
// one without an owner.
#[test]
fn a_resource_matching_twice_stays_below_its_owner() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    for index in 0..12 {
        child(
            &store,
            &actor,
            &rack,
            K::Device,
            &format!("edge-{index:02}"),
        )?;
    }
    let twice = Command::Write(api::Write {
        parent: Some(rack.clone()),
        kind: K::Device as i32,
        changes: vec![
            text_field("name", "edge-12"),
            text_field("description", "An edge switch"),
        ],
        ..Default::default()
    });
    call(&store, &actor, twice)?;
    for (focus, expected) in [(None, 0), (Some(&rack), 13)] {
        let query = api::Query {
            level_only: true,
            focus: focus.cloned(),
            search: "edge".into(),
            limit: 25,
            ..query()
        };
        let ids = browsed_ids(&browse_all(&store, &actor, &query)?);
        assert_eq!(ids.len(), expected);
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), expected);
        assert_eq!(ids, counted_ids(&store, &actor, &query)?);
    }
    Ok(())
}

// A scope check needs a single visible match, including when a hidden owner makes a
// resource a root. It must not load a rack's children or sort the whole top level.
#[test]
fn level_presence_stops_at_one_permitted_match() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
    for port in 1..=32 {
        child(&store, &actor, &host, K::Port, &format!("port-{port}"))?;
    }
    let mut hidden = operator();
    hidden.grants[0].scope = Scope::Kinds(vec![K::Device, K::Port]);
    let mut names = operator();
    names.grants[0].read = Fields::Selected(vec!["name".into()]);
    let before = store.usage()?;
    store.set_diagnostic_query_check(|_, statement| {
        assert!(
            !statement.contains(" AS ordering") && !statement.contains("o.asset_id AS object"),
            "presence must not retrieve an ordered level or collect its edges: {statement}"
        );
        if statement.contains("RETURN a.asset_id AS key") {
            assert!(statement.ends_with(" LIMIT 1"), "{statement}");
        }
    });
    let present = |reader: &Context, focus: Option<&wire::AssetRef>, kind: K, term: &str| {
        let query = api::Query {
            level_only: true,
            focus: focus.cloned(),
            kinds: vec![kind as i32],
            search: term.into(),
            ..query()
        };
        match call(&store, reader, Command::QueryPresence(query))? {
            Reply::QueryPresence(result) => Ok(result.present),
            _ => Err(Error::Corrupt),
        }
    };
    assert!(present(&actor, None, K::Rack, "")?);
    assert!(!present(&actor, None, K::Device, "")?);
    assert!(!present(&actor, None, K::Port, "port")?);
    assert!(present(&hidden, None, K::Device, "")?);
    assert!(present(&names, None, K::Port, "")?);
    assert!(present(&actor, Some(&rack), K::Device, "edge")?);
    assert!(!present(&actor, Some(&rack), K::Port, "")?);
    assert!(present(&actor, Some(&host), K::Port, "port-32")?);
    assert!(!present(&names, Some(&host), K::Port, "")?);
    assert!(!present(&actor, Some(&host), K::Port, "absent")?);
    assert_eq!(before, store.usage()?);
    Ok(())
}

/// Permitted owner and occupant names of every listed resource, by its own identity.
fn surroundings(page: &api::BrowsePage) -> BTreeMap<String, (Vec<String>, Vec<String>)> {
    let names = |related: &[api::OwnerContext]| -> Vec<String> {
        related.iter().map(|other| other.name.clone()).collect()
    };
    page.contexts
        .iter()
        .map(|context| {
            (
                context.target.as_ref().expect("target").asset_id.clone(),
                (names(&context.owners), names(&context.occupants)),
            )
        })
        .collect()
}

// Six cards with equal port labels are told apart by slot and card in one bounded page,
// and a hidden owner or occupant leaves no trace instead of a guess.
#[test]
fn physical_rows_carry_their_permitted_surroundings() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let chassis = child(&store, &actor, &rack, K::Device, "core-01")?;
    let mut slots = Vec::new();
    for slot in 1..=2 {
        let position = position_fixture(
            &store,
            &actor,
            chassis.clone(),
            &format!("slot-{slot}"),
            api::PhysicalComponentKind::LineCard,
        )?;
        let card = create(&store, &actor, K::PhysicalComponent, &format!("LC-0{slot}"))?;
        install_component(&store, &actor, position.clone(), card.clone())?;
        let port = child(&store, &actor, &card, K::Port, "31")?;
        slots.push((position, card, port));
    }
    let empty = position_fixture(
        &store,
        &actor,
        chassis.clone(),
        "slot-3",
        api::PhysicalComponentKind::LineCard,
    )?;
    let owned = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();

    let level = api::Query {
        view: api::View::Hardware as i32,
        level_only: true,
        focus: Some(chassis.clone()),
        include_context: true,
        ..query()
    };
    let shown = surroundings(&browse(&store, &actor, level.clone())?);
    assert_eq!(shown[&slots[0].0.asset_id].1, ["LC-01"]);
    assert_eq!(shown[&slots[1].0.asset_id].1, ["LC-02"]);
    assert_eq!(shown[&empty.asset_id].1, owned(&[]));

    let search = api::Query {
        view: api::View::Hardware as i32,
        search: "31".into(),
        include_context: true,
        ..query()
    };
    let shown = surroundings(&browse(&store, &actor, search.clone())?);
    for (index, (_, _, port)) in slots.iter().enumerate() {
        let number = index + 1;
        assert_eq!(
            shown[&port.asset_id].0,
            [
                "core-01".to_owned(),
                format!("slot-{number}"),
                format!("LC-0{number}")
            ]
        );
    }
    let device = api::Query {
        search: "core-01".into(),
        ..search.clone()
    };
    let shown = surroundings(&browse(&store, &actor, device)?);
    assert_eq!(shown[&chassis.asset_id].0, ["R07"]);

    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        [&chassis, &slots[0].0, &slots[0].2, &slots[1].0, &slots[1].1]
            .into_iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    let shown = surroundings(&browse(&store, &restricted, level)?);
    assert_eq!(shown[&slots[0].0.asset_id].1, owned(&[]));
    assert_eq!(shown[&slots[1].0.asset_id].1, ["LC-02"]);
    let shown = surroundings(&browse(&store, &restricted, search)?);
    assert_eq!(shown[&slots[0].2.asset_id].0, owned(&[]));
    Ok(())
}

// Two hosts of one name have a port of one name. Their racks tell them apart, unless a rack
// is hidden: then its host only looks like one without a place.
#[test]
fn equal_hosts_carry_the_places_around_them() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let site = create(&store, &actor, K::Site, "Main site")?;
    let mut visible = vec![AssetRef::try_from(&site)?];
    let mut ports = Vec::new();
    for name in ["R07", "R08"] {
        let rack = child(&store, &actor, &site, K::Rack, name)?;
        let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
        let port = child(&store, &actor, &host, K::Port, "Gi1/0/24")?;
        if name == "R08" {
            visible.push(AssetRef::try_from(&rack)?);
        }
        visible.extend([AssetRef::try_from(&host)?, AssetRef::try_from(&port)?]);
        ports.push((host, port));
    }
    let search = |focus: Option<&wire::AssetRef>| api::Query {
        view: api::View::Overview as i32,
        search: "Gi1/0/24".into(),
        include_context: true,
        focus: focus.cloned(),
        ..query()
    };
    let places = |actor: &Context, query: api::Query| -> Result<Vec<Vec<String>>, Error> {
        let page = browse(&store, actor, query)?;
        Ok(ports
            .iter()
            .filter_map(|(_, port)| {
                let context = page
                    .contexts
                    .iter()
                    .find(|context| context.target.as_ref() == Some(port))?;
                let path = context.host_place.iter().chain(&context.owners);
                Some(path.map(|owner| owner.name.clone()).collect())
            })
            .collect())
    };
    assert_eq!(
        places(&actor, search(None))?,
        [
            ["Main site", "R07", "edge-07"],
            ["Main site", "R08", "edge-07"]
        ]
    );
    // Inside a host nothing above it is repeated.
    assert_eq!(places(&actor, search(Some(&ports[0].0)))?, [["edge-07"]]);

    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(visible.into_iter().collect());
    assert_eq!(
        places(&restricted, search(None))?,
        [vec!["edge-07"], vec!["Main site", "R08", "edge-07"]]
    );
    Ok(())
}

// Two hosts of one name in one rack differ only in their descriptions. Rows of the hosts
// carry them where the name repeats, and a path carries that of the host it leads through;
// a description that may not be read is not mentioned in either.
#[test]
fn equal_hosts_of_one_rack_carry_their_descriptions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let host = |name: &str, description: &str| -> Result<wire::AssetRef, Error> {
        let write = api::Write {
            parent: Some(rack.clone()),
            kind: K::Device as i32,
            changes: vec![
                text_field("name", name),
                text_field("description", description),
            ],
            ..Default::default()
        };
        match call(&store, &actor, Command::Write(write))? {
            Reply::Mutation(created) => Ok(created.targets[0].clone()),
            _ => Err(Error::Corrupt),
        }
    };
    let mut ports = Vec::new();
    for (name, description) in [
        ("edge-12", "Upper switch"),
        ("edge-12", "Lower switch"),
        ("edge-13", "The only one of its name"),
    ] {
        let owner = host(name, description)?;
        for port in ["Gi1/0/25", "Gi1/0/26"] {
            ports.push((owner.clone(), child(&store, &actor, &owner, K::Port, port)?));
        }
    }
    let told = |actor: &Context| -> Result<Vec<String>, Error> {
        let search = api::Query {
            search: "Gi1/0".into(),
            include_context: true,
            ..query()
        };
        let page = browse(&store, actor, search)?;
        Ok(ports
            .iter()
            .map(|(owner, port)| {
                let context = page
                    .contexts
                    .iter()
                    .find(|context| context.target.as_ref() == Some(port))
                    .expect("listed port");
                assert_eq!(context.host_place[0].description, "", "one rack");
                assert_eq!(context.owners[0].target.as_ref(), Some(owner));
                context.owners[0].description.clone()
            })
            .collect())
    };
    let path = |actor: &Context, port: &wire::AssetRef| -> Result<Vec<String>, Error> {
        let read = api::Read {
            target: Some(port.clone()),
            ..Default::default()
        };
        let Reply::Detail(card) = call(&store, actor, Command::Read(read))? else {
            return Err(Error::Corrupt);
        };
        let level = api::Query {
            focus: Some(port.clone()),
            level_only: true,
            include_context: true,
            ..query()
        };
        let Reply::Page(list) = call(&store, actor, Command::Query(level))? else {
            return Err(Error::Corrupt);
        };
        assert_eq!(card.path, list.focus_path);
        let resources = list.focus_path.expect("path").resources;
        Ok(resources
            .into_iter()
            .map(|place| place.description)
            .collect())
    };
    let upper = "Upper switch";
    let lower = "Lower switch";
    assert_eq!(told(&actor)?, [upper, upper, lower, lower, "", ""]);
    assert_eq!(path(&actor, &ports[2].1)?, ["", lower, ""]);
    assert_eq!(path(&actor, &ports[2].0)?, ["", lower]);

    let mut names_only = operator();
    names_only.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    assert_eq!(told(&names_only)?, [""; 6]);
    assert_eq!(path(&names_only, &ports[2].1)?, ["", "", ""]);

    // Clearing one description leaves its card, its ports and the other host readable.
    let target = &ports[2].0;
    let clear = api::Write {
        target: Some(target.clone()),
        expected: Some(store.asset(AssetRef::try_from(target)?)?.revision),
        kind: K::Device as i32,
        changes: vec![wire::Field {
            name: "description".into(),
            value: Some(wire::field::Value::Clear(wire::NullValue::NullValue as i32)),
        }],
        ..Default::default()
    };
    call(&store, &actor, Command::Write(clear))?;
    assert_eq!(path(&actor, target)?, ["", ""]);
    assert_eq!(path(&actor, &ports[2].1)?, ["", "", ""]);
    assert_eq!(told(&actor)?, [upper, upper, "", "", "", ""]);
    Ok(())
}

// One address is used in two spaces of one name. Its rows carry the space, and the description
// of the space where the name repeats. What may not be read about a space, or about the
// address being in it, leaves only the address; a bare reference never gets a space.
#[test]
fn addresses_and_prefixes_carry_their_address_space() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut spaces = Vec::new();
    let mut rows = Vec::new();
    for (name, description) in [
        ("Production", "Customer traffic"),
        ("Production", "Management"),
        ("Laboratory", "The only one of its name"),
    ] {
        let write = api::Write {
            kind: K::AddressSpace as i32,
            changes: vec![
                text_field("name", name),
                text_field("description", description),
            ],
            ..Default::default()
        };
        let Reply::Mutation(space) = call(&store, &actor, Command::Write(write))? else {
            panic!("space");
        };
        let space = space.targets[0].clone();
        for (kind, name, cidr) in [
            (K::Prefix, "lan", "192.0.2.0/24"),
            (K::IpAddress, "192.0.2.21", "192.0.2.21/32"),
        ] {
            let network = api::Network {
                kind: kind as i32,
                name: name.into(),
                cidr: cidr.into(),
                address_space: Some(space.clone()),
                sharing: api::SharedUse::Exclusive as i32,
                ..Default::default()
            };
            let Reply::Mutation(created) = call(&store, &actor, Command::Network(network))? else {
                panic!("network");
            };
            rows.push(created.targets[0].clone());
        }
        spaces.push(space);
    }
    let bare = api::Address {
        address: Some("192.0.2.77".into()),
        ..Default::default()
    };
    let unassigned = api::Network {
        kind: K::Prefix as i32,
        cidr: "198.51.100.0/24".into(),
        sharing: api::SharedUse::Exclusive as i32,
        ..Default::default()
    };
    for command in [Command::Address(bare), Command::Network(unassigned)] {
        let Reply::Mutation(created) = call(&store, &actor, command)? else {
            panic!("resource of no known space");
        };
        rows.push(created.targets[0].clone());
    }

    // What each row, in the order of creation, says about the space that it is in.
    let told = |actor: &Context, query: &api::Query| -> Result<Vec<Vec<String>>, Error> {
        let page = browse(&store, actor, query.clone())?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                let context = page
                    .contexts
                    .iter()
                    .find(|context| context.target.as_ref() == Some(row))?;
                assert!(context.host_place.is_empty() && context.alternative_owners.is_empty());
                let owners = context.owners.iter();
                Some(
                    owners
                        .map(|owner| {
                            assert_eq!(owner.kind, K::AddressSpace as i32);
                            assert!(spaces.contains(owner.target.as_ref().expect("target")));
                            format!("{}: {}", owner.name, owner.description)
                        })
                        .collect(),
                )
            })
            .collect())
    };
    let everywhere = api::Query {
        include_context: true,
        ..query()
    };
    let none = Vec::<String>::new;
    let space = |text: &str| vec![text.to_owned()];
    let customer = || space("Production: Customer traffic");
    let management = || space("Production: Management");
    let laboratory = || space("Laboratory: ");
    assert_eq!(
        told(&actor, &everywhere)?,
        [
            customer(),
            customer(),
            management(),
            management(),
            laboratory(),
            laboratory(),
            none(),
            none()
        ]
    );
    // The space that the list is in still names itself, as any other owner does.
    let level = api::Query {
        view: api::View::Network as i32,
        level_only: true,
        focus: Some(spaces[2].clone()),
        ..everywhere.clone()
    };
    let inside = told(&actor, &level)?;
    assert!(!inside.is_empty() && inside.iter().all(|told| *told == laboratory()));

    // A hidden space says nothing, and the name of the other one no longer repeats.
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        rows.iter()
            .chain(&spaces[1..])
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    assert_eq!(
        told(&restricted, &everywhere)?,
        [
            none(),
            none(),
            space("Production: "),
            space("Production: "),
            laboratory(),
            laboratory(),
            none(),
            none()
        ]
    );
    // Without the right to read which space an address is in, no row names one.
    let mut unplaced = operator();
    unplaced.grants[0].read = Fields::Selected(vec!["name".into(), "cidr".into()]);
    assert_eq!(told(&unplaced, &everywhere)?, vec![none(); 8]);
    // Without the right to read names, the space itself stays unnamed and so unmentioned.
    let mut unnamed = operator();
    unnamed.grants[0].read = Fields::Selected(vec!["cidr".into(), "address_space".into()]);
    assert_eq!(told(&unnamed, &everywhere)?, vec![none(); 8]);
    Ok(())
}

// An empty resource is known before its level is opened. Neither a filter nor a view makes
// one of a resource that owns something, and a hidden child does not betray itself.
#[test]
fn browsing_names_resources_that_own_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let empty = child(&store, &actor, &rack, K::Device, "edge-08")?;
    let software = child(
        &store,
        &actor,
        &rack,
        K::Device,
        "edge-09 with software only",
    )?;
    child(&store, &actor, &software, K::SoftwareInstallation, "Debian")?;
    let used = child(&store, &actor, &host, K::Port, "Gi1/0/23")?;
    let free = child(&store, &actor, &host, K::Port, "Gi1/0/24")?;
    let cage = position_fixture(
        &store,
        &actor,
        used.clone(),
        "sfp",
        api::PhysicalComponentKind::Transceiver,
    )?;
    let optic = create(&store, &actor, K::PhysicalComponent, "optic")?;
    install_component(&store, &actor, cage.clone(), optic.clone())?;
    let spaces = create(&store, &actor, K::AddressSpace, "space")?;

    let childless = |actor: &Context, query: api::Query| -> Result<BTreeSet<String>, Error> {
        let page = browse(&store, actor, query)?;
        Ok(page
            .contexts
            .iter()
            .filter(|context| context.childless)
            .map(|context| context.target.as_ref().expect("target").asset_id.clone())
            .collect())
    };
    let level = |focus: Option<&wire::AssetRef>| api::Query {
        view: api::View::Hardware as i32,
        level_only: true,
        focus: focus.cloned(),
        include_context: true,
        ..query()
    };
    let ids = |targets: &[&wire::AssetRef]| -> BTreeSet<String> {
        targets.iter().map(|t| t.asset_id.clone()).collect()
    };
    assert_eq!(childless(&actor, level(None))?, ids(&[]));
    assert_eq!(childless(&actor, level(Some(&rack)))?, ids(&[&empty]));
    assert_eq!(childless(&actor, level(Some(&host)))?, ids(&[&free]));
    assert_eq!(childless(&actor, level(Some(&used)))?, ids(&[]));
    assert_eq!(childless(&actor, level(Some(&cage)))?, ids(&[&optic]));
    let filtered = api::Query {
        search: "edge".into(),
        ..level(Some(&rack))
    };
    assert_eq!(childless(&actor, filtered)?, ids(&[&empty]));
    // Addresses are found by range, so an address space is not known to be empty.
    let network = api::Query {
        view: api::View::Network as i32,
        ..level(None)
    };
    let page = browse(&store, &actor, network)?;
    let space = page.contexts.iter().find(|context| {
        context
            .target
            .as_ref()
            .is_some_and(|t| t.asset_id == spaces.asset_id)
    });
    assert!(!space.expect("listed space").childless);

    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        [&rack, &host, &used]
            .into_iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    assert_eq!(childless(&restricted, level(Some(&host)))?, ids(&[&used]));

    // A card opened by its address has no level beside it to learn this from.
    let card = |actor: &Context, target: &wire::AssetRef| -> Result<bool, Error> {
        let read = api::Read {
            target: Some(target.clone()),
            ..Default::default()
        };
        match call(&store, actor, Command::Read(read))? {
            Reply::Detail(detail) => Ok(detail.childless),
            _ => Err(Error::Corrupt),
        }
    };
    for (target, expected) in [
        (&rack, false),
        (&software, false),
        (&used, false),
        (&spaces, false),
        (&empty, true),
        (&free, true),
        (&optic, true),
    ] {
        assert_eq!(card(&actor, target)?, expected, "{}", target.asset_id);
    }
    assert!(card(&restricted, &used)?);
    Ok(())
}

// Children are read a bounded number at a time: a switch with more ports than that must not
// make its neighbour with a single port look empty.
#[test]
fn a_wide_neighbour_does_not_hide_what_others_own() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let wide = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let narrow = child(&store, &actor, &rack, K::Device, "edge-08")?;
    let empty = child(&store, &actor, &rack, K::Device, "edge-09")?;
    child(&store, &actor, &narrow, K::Port, "1")?;
    let ports = (0..300).map(|index| format!("{index:03}"));
    create_many(&store, &actor, Some(&wide), K::Port, ports, "")?;
    let page = browse(
        &store,
        &actor,
        api::Query {
            level_only: true,
            focus: Some(rack),
            include_context: true,
            ..query()
        },
    )?;
    let childless: Vec<_> = page
        .contexts
        .iter()
        .filter(|context| context.childless)
        .map(|context| context.target.clone().expect("target"))
        .collect();
    assert_eq!(childless, [empty]);
    Ok(())
}

// More hidden resources than one read holds must not make their owner look empty while a
// permitted one is among them, wherever it comes up.
#[test]
fn hidden_resources_do_not_crowd_out_a_visible_one() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let wide = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let names = (0..300).map(|index| format!("{index:03}"));
    let ports = create_many(&store, &actor, Some(&wide), K::Port, names, "")?;
    let childless = |port: Option<&wire::AssetRef>| -> Result<bool, Box<dyn std::error::Error>> {
        let mut restricted = operator();
        restricted.grants[0].scope = Scope::Targets(
            [&rack, &wide]
                .into_iter()
                .chain(port)
                .map(AssetRef::try_from)
                .collect::<Result<_, _>>()?,
        );
        let page = browse(
            &store,
            &restricted,
            api::Query {
                level_only: true,
                focus: Some(rack.clone()),
                include_context: true,
                ..query()
            },
        )?;
        Ok(page.contexts[0].childless)
    };
    for port in [&ports[0], &ports[150], &ports[299]] {
        assert!(!childless(Some(port))?);
    }
    assert!(childless(None)?);
    Ok(())
}

// A reader of a few resources in an estate with many relations takes the lookup path,
// which must reach the same answer as reading the relations in sequence.
#[test]
fn a_narrow_reader_gets_the_same_top_level() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let mut ports = Vec::new();
    for index in 0..16 {
        ports.push(child(
            &store,
            &actor,
            &host,
            K::Port,
            &format!("{index:02}"),
        )?);
    }
    let query = api::Query {
        level_only: true,
        ..query()
    };
    for (permitted, expected) in [
        (vec![&rack, &host], &rack),
        (vec![&host, &ports[3]], &host),
        (vec![&ports[3]], &ports[3]),
    ] {
        let mut narrow = operator();
        narrow.grants[0].scope = Scope::Targets(
            permitted
                .into_iter()
                .map(AssetRef::try_from)
                .collect::<Result<_, _>>()?,
        );
        let pages = browse_all(&store, &narrow, &query)?;
        assert_eq!(browsed_ids(&pages), from_ref(&expected.asset_id));
    }
    Ok(())
}

// Prefix contents come from two merged sources, which must continue as one order.
#[test]
fn browsing_a_prefix_merges_members_and_allocations() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "space")?;
    let network = |kind: K, name: &str, cidr: &str| {
        Command::Network(api::Network {
            kind: kind as i32,
            name: name.into(),
            cidr: cidr.into(),
            address_space: Some(space.clone()),
            sharing: api::SharedUse::Exclusive as i32,
            ..Default::default()
        })
    };
    let Reply::Mutation(prefix) = call(&store, &actor, network(K::Prefix, "lan", "192.0.2.0/24"))?
    else {
        panic!("prefix");
    };
    for host in [3, 5, 7] {
        let name = format!("192.0.2.{host}");
        call(
            &store,
            &actor,
            network(K::IpAddress, &name, &format!("{name}/32")),
        )?;
        store.workspace(
            &actor,
            api::Request {
                command: Some(Command::Address(api::Address {
                    address: Some(format!("192.0.2.{}", host + 1)),
                    prefix: Some(prefix.targets[0].clone()),
                    ..Default::default()
                })),
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
            },
            100,
        )?;
    }
    for limit in [1, 2, 4, 20] {
        for descending in [false, true] {
            let query = api::Query {
                view: api::View::Network as i32,
                level_only: true,
                focus: Some(prefix.targets[0].clone()),
                limit,
                descending,
                ..query()
            };
            let ids = browsed_ids(&browse_all(&store, &actor, &query)?);
            assert_eq!(ids.len(), 6);
            assert_eq!(ids, counted_ids(&store, &actor, &query)?);
        }
    }
    Ok(())
}

// A text found in most of the inventory is read by scanning it, a rare one by its keys.
// Either way a resource is listed once however many of its fields match, a match in a
// hidden field does not reveal it, and addresses local to a host stay out.
#[test]
fn a_text_lists_each_permitted_match_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let write = |changes: Vec<wire::Field>| -> Result<String, Error> {
        let write = api::Write {
            kind: K::Device as i32,
            changes,
            ..Default::default()
        };
        match call(&store, &actor, Command::Write(write))? {
            Reply::Mutation(created) => Ok(created.targets[0].asset_id.clone()),
            _ => Err(Error::Corrupt),
        }
    };
    let mut named = Vec::new();
    for index in 0..30 {
        named.push(write(vec![
            text_field("name", &format!("edge {index:02}")),
            text_field("description", "An EDGE switch"),
        ])?);
    }
    let described = write(vec![
        text_field("name", "spine"),
        text_field("description", "Behind every edge and only one Border"),
    ])?;
    for address in ["127.0.0.1", "192.0.2.7"] {
        let address = api::Address {
            address: Some(address.into()),
            changes: vec![text_field(
                "description",
                &format!("Border and edge {address}"),
            )],
            ..Default::default()
        };
        call(&store, &actor, Command::Address(address))?;
    }
    let search = |text: &str, limit| api::Query {
        search: text.into(),
        omit_host_local: true,
        limit,
        ..query()
    };
    let mut names_only = operator();
    names_only.grants[0].read = Fields::Selected(vec!["name".into()]);
    for limit in [1, 7, 100] {
        let found = |actor: &Context, text| -> Result<Vec<String>, Error> {
            let query = search(text, limit);
            let ids = browsed_ids(&browse_all(&store, actor, &query)?);
            assert_eq!(ids, counted_ids(&store, actor, &query)?, "{text} {limit}");
            Ok(ids)
        };
        let wide = found(&actor, "Edge")?;
        assert_eq!(wide.len(), 32, "30 names, a description and a LAN address");
        assert_eq!(wide.iter().collect::<BTreeSet<_>>().len(), 32);
        assert!(wide.contains(&described));
        let rare = found(&actor, "border")?;
        assert_eq!(rare.len(), 2, "a description and a LAN address");
        assert!(rare.contains(&described));
        assert_eq!(found(&names_only, "edge")?, named);
        assert_eq!(found(&names_only, "border")?, Vec::<String>::new());
        assert_eq!(found(&actor, "absent")?, Vec::<String>::new());
    }
    // An empty selection probes relaxed filters. One readable match suffices,
    // even if many resources and several fields per resource match the text.
    static PROBES: AtomicI64 = AtomicI64::new(0);
    store.set_diagnostic_query_check(|_, statement| {
        if statement.contains("a.name_sort CONTAINS") {
            PROBES.fetch_add(1, Ordering::Relaxed);
            assert!(
                statement.ends_with("RETURN a.asset_id AS key LIMIT 1"),
                "presence must not retrieve all matching fields: {statement}"
            );
        }
    });
    let present = |reader: &Context, text| -> Result<bool, Error> {
        match call(&store, reader, Command::QueryPresence(search(text, 100)))? {
            Reply::QueryPresence(result) => Ok(result.present),
            _ => Err(Error::Corrupt),
        }
    };
    assert!(present(&actor, "Edge")?);
    assert!(!present(&names_only, "border")?);
    assert!(!present(&actor, "edge 127.0.0.1")?);
    assert!(present(&actor, "edge 192.0.2.7")?);
    assert!(PROBES.load(Ordering::Relaxed) > 0);
    Ok(())
}

/// The rows of a page that the scope does not hold.
fn outside_ids(page: &api::BrowsePage) -> BTreeSet<String> {
    page.contexts
        .iter()
        .filter(|context| context.outside_scope)
        .map(|context| context.target.as_ref().expect("target").asset_id.clone())
        .collect()
}

// A search of everything marks what is outside the current scope. The marks must name exactly
// the rows that the same search within that scope does not find, by every kind of scope.
#[test]
fn a_page_marks_what_a_search_within_the_scope_would_not_find() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut blocks = Vec::new();
    for space in ["edge production", "edge laboratory"] {
        let space = create(&store, &actor, K::AddressSpace, space)?;
        for (kind, name, cidr) in [
            (K::Prefix, "edge lan", "192.0.2.0/24"),
            (K::IpAddress, "edge gateway", "192.0.2.1/32"),
            (K::Prefix, "edge wan", "198.51.100.0/24"),
        ] {
            let network = api::Network {
                kind: kind as i32,
                name: name.into(),
                cidr: cidr.into(),
                address_space: Some(space.clone()),
                sharing: api::SharedUse::Exclusive as i32,
                ..Default::default()
            };
            let Reply::Mutation(created) = call(&store, &actor, Command::Network(network))? else {
                panic!("network");
            };
            blocks.push((space.clone(), created.targets[0].clone()));
        }
    }
    let (space, prefix) = &blocks[0];
    // A prefix of no known space is in none, and does not keep the others from being told.
    let unassigned = api::Network {
        kind: K::Prefix as i32,
        name: "edge unassigned".into(),
        cidr: "192.0.2.0/25".into(),
        sharing: api::SharedUse::Exclusive as i32,
        ..Default::default()
    };
    call(&store, &actor, Command::Network(unassigned))?;
    let mut sites = Vec::new();
    for site in ["edge east", "edge west"] {
        let site = create(&store, &actor, K::Site, site)?;
        let rack = child(&store, &actor, &site, K::Rack, "edge rack")?;
        // Equal names share their place in the order, so only the identity continues it.
        for name in ["edge", "edge", "Edge 1", "edge 2", "spine"] {
            child(&store, &actor, &rack, K::Device, name)?;
        }
        sites.push((site, rack));
    }
    create(&store, &actor, K::Device, "edge nowhere")?;
    let (site, rack) = &sites[1];
    let sited = api::NetworkSelection {
        sites: vec![site.clone()],
        ..Default::default()
    };
    let nowhere = api::NetworkSelection {
        unplaced: true,
        ..Default::default()
    };
    let scopes = [
        (vec![rack.clone()], None),
        (vec![site.clone()], None),
        (vec![space.clone()], None),
        (vec![prefix.clone()], None),
        (vec![rack.clone(), space.clone()], None),
        (Vec::new(), Some(sited.clone())),
        (Vec::new(), Some(nowhere)),
        (vec![rack.clone()], Some(sited)),
    ];
    let wide = api::Query {
        search: "edge".into(),
        include_context: true,
        limit: 3,
        ..query()
    };
    let pages = browse_all(&store, &actor, &wide)?;
    let marked = |actor: &Context, scope: &api::WorkingScope| -> Result<BTreeSet<_>, Error> {
        let mut outside = BTreeSet::new();
        let mut after = None;
        for plain in &pages {
            let browse = api::Browse {
                query: Some(wide.clone()),
                after,
                scope: Some(Box::new(scope.clone())),
            };
            let page = browse_page(&store, actor, browse)?;
            assert_eq!(page.items, plain.items, "a scope filters nothing");
            outside.extend(outside_ids(&page));
            after = last_shown(&page);
        }
        Ok(outside)
    };
    let all: BTreeSet<_> = browsed_ids(&pages).into_iter().collect();
    for (roots, network) in scopes {
        let narrow = api::Query {
            roots: roots.clone(),
            network: network.clone().map(Into::into),
            ..wide.clone()
        };
        let inside: BTreeSet<_> = browsed_ids(&browse_all(&store, &actor, &narrow)?)
            .into_iter()
            .collect();
        assert!(!inside.is_empty() && inside.len() < all.len());
        let scope = api::WorkingScope { roots, network };
        let outside: BTreeSet<_> = all.difference(&inside).cloned().collect();
        assert_eq!(marked(&actor, &scope)?, outside, "{scope:?}");
    }

    // A root that was replaced holds nothing, and the page says so instead of failing.
    let gone = api::WorkingScope {
        roots: vec![wire::AssetRef {
            incarnation: site.incarnation.clone(),
            ..rack.clone()
        }],
        network: None,
    };
    assert_eq!(marked(&actor, &gone)?, all);
    Ok(())
}

// The marks are found from the rows upwards: a scope wider than one that may be listed whole
// must not make a search fail.
#[test]
fn a_scope_of_any_width_tells_what_is_outside() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "R07")?;
    let hosts = (0..1_100).map(|index| format!("host {index:04}"));
    let hosts = create_many(&store, &actor, Some(&rack), K::Device, hosts, "")?;
    let spare = create(&store, &actor, K::Device, "host 0000 spare")?;
    let browse = api::Browse {
        query: Some(api::Query {
            search: "host 0000".into(),
            include_context: true,
            ..query()
        }),
        after: None,
        scope: Some(Box::new(api::WorkingScope {
            roots: vec![rack],
            network: None,
        })),
    };
    let page = browse_page(&store, &actor, browse.clone())?;
    assert_eq!(page.items.len(), 2);
    assert_eq!(outside_ids(&page), BTreeSet::from([spare.asset_id.clone()]));

    // To somebody who may not see the rack, its host is no less outside than the other one.
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        [&hosts[0], &spare]
            .into_iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    let page = browse_page(&store, &restricted, browse.clone())?;
    assert_eq!(page.items.len(), 2);
    assert_eq!(outside_ids(&page).len(), 2);

    // Without the contexts there is no place for the answer.
    let mut unanswerable = browse;
    unanswerable.query.as_mut().expect("query").include_context = false;
    assert!(matches!(
        browse_page(&store, &actor, unanswerable),
        Err(Error::Invalid)
    ));
    Ok(())
}

// A scope of networks is compared with a page as a whole: a longer page asks the database for
// nothing more, whether its rows are allocated addresses, recorded ones or VLANs.
#[test]
fn a_network_scope_is_compared_with_a_page_at_once() -> TestResult {
    const MANY: u32 = 12;
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let save = |command| -> Result<wire::AssetRef, Error> {
        let request = api::Request {
            working: Some(api::WorkingContext {
                expected: Some(store.usage()?.revision),
                ..Default::default()
            }),
            command: Some(command),
        };
        let Some(Reply::Mutation(saved)) = store.workspace(&actor, request, 100)?.result else {
            return Err(Error::Corrupt);
        };
        saved.targets.into_iter().next().ok_or(Error::Missing)
    };
    let space = create(&store, &actor, K::AddressSpace, "lab")?;
    let links = [
        create(&store, &actor, K::L2Domain, "left")?,
        create(&store, &actor, K::L2Domain, "right")?,
    ];
    let allocation = |kind: K, cidr: String| {
        Command::Network(api::Network {
            kind: kind as i32,
            name: cidr.clone(),
            cidr,
            address_space: Some(space.clone()),
            sharing: api::SharedUse::Exclusive as i32,
            ..Default::default()
        })
    };
    let prefixes = [
        save(allocation(K::Prefix, "192.0.2.0/24".into()))?,
        save(allocation(K::Prefix, "198.51.100.0/24".into()))?,
    ];
    // Every other resource belongs to the scope.
    let mut expected = BTreeMap::<i32, BTreeSet<String>>::new();
    for index in 1..=MANY {
        let side = (index % 2) as usize;
        let network = ["192.0.2", "198.51.100"][side];
        let known = api::Address {
            address: Some(format!("{network}.{}/24", 100 + index)),
            prefix: Some(prefixes[side].clone()),
            ..Default::default()
        };
        let vlan = api::Network {
            kind: K::Vlan as i32,
            name: format!("vlan {index}"),
            link: Some(links[side].clone()),
            vlan_id: Some(100 + index),
            sharing: api::SharedUse::Exclusive as i32,
            ..Default::default()
        };
        for (kind, command) in [
            (
                K::IpAddress,
                allocation(K::IpAddress, format!("{network}.{index}/32")),
            ),
            (K::AddressReference, Command::Address(known)),
            (K::Vlan, Command::Network(vlan)),
        ] {
            let saved = save(command)?;
            let outside = expected.entry(kind as i32).or_default();
            if side == 1 {
                outside.insert(saved.asset_id);
            }
        }
    }

    static STATEMENTS: AtomicI64 = AtomicI64::new(0);
    store.set_diagnostic_query_inputs_check(|_, _| {
        STATEMENTS.fetch_add(1, Ordering::Relaxed);
    });
    let scope = api::WorkingScope {
        roots: vec![prefixes[0].clone(), links[0].clone()],
        network: None,
    };
    let read = |kind, limit, scope| -> Result<(api::BrowsePage, i64), Error> {
        let browse = api::Browse {
            query: Some(api::Query {
                kinds: vec![kind],
                include_context: true,
                limit,
                ..query()
            }),
            after: None,
            scope,
        };
        let before = STATEMENTS.load(Ordering::Relaxed);
        let page = browse_page(&store, &actor, browse)?;
        Ok((page, STATEMENTS.load(Ordering::Relaxed) - before))
    };
    for (kind, outside) in expected {
        let mut added = Vec::new();
        for limit in [2, MANY] {
            let (_, plain) = read(kind, limit, None)?;
            let (page, compared) = read(kind, limit, Some(Box::new(scope.clone())))?;
            assert_eq!(page.items.len(), limit as usize);
            added.push(compared - plain);
            if limit == MANY {
                assert_eq!(outside_ids(&page), outside, "kind {kind}");
            }
        }
        assert_eq!(added[0], added[1], "kind {kind}: statements for the scope");
    }
    Ok(())
}

// A search looks into built-in values and into searchable defined ones together. A match in
// either lists the resource once, and only through a value its reader may see.
#[test]
fn a_text_is_found_in_built_in_and_defined_values() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let define = |name: &str, searchable| -> Result<String, Error> {
        let definition = api::Definition {
            name: name.into(),
            kinds: vec![K::Device as i32],
            r#type: api::FieldType::Text as i32,
            searchable,
            ..Default::default()
        };
        match call(&store, &actor, Command::Definition(definition))? {
            Reply::Definitions(saved) => saved
                .items
                .into_iter()
                .find(|item| item.name == name)
                .map(|item| item.id)
                .ok_or(Error::Missing),
            _ => Err(Error::Corrupt),
        }
    };
    let note = define("Note", true)?;
    let unsearched = define("Unsearched", false)?;
    let device = |fields: &[(&str, &str)]| -> Result<String, Error> {
        let write = api::Write {
            kind: K::Device as i32,
            changes: fields.iter().map(|(n, v)| text_field(n, v)).collect(),
            ..Default::default()
        };
        match call(&store, &actor, Command::Write(write))? {
            Reply::Mutation(created) => Ok(created.targets[0].asset_id.clone()),
            _ => Err(Error::Corrupt),
        }
    };
    let named = device(&[("name", "a edge")])?;
    let noted = device(&[("name", "b spine"), (&note, "Behind the EDGE")])?;
    let both = device(&[("name", "c edge"), (&note, "edge again")])?;
    device(&[("name", "d spine"), (&unsearched, "edge")])?;
    let before = store.usage()?;
    for (read, expected) in [
        (Fields::All, vec![&named, &noted, &both]),
        (Fields::Selected(vec!["name".into()]), vec![&named, &both]),
        (
            Fields::Selected(vec!["name".into(), note.clone()]),
            vec![&named, &noted, &both],
        ),
        (Fields::Selected(vec![unsearched.clone()]), vec![]),
    ] {
        let mut reader = operator();
        reader.grants[0].read = read;
        for limit in [1, 25] {
            let query = api::Query {
                search: "Edge".into(),
                limit,
                ..query()
            };
            let found = browsed_ids(&browse_all(&store, &reader, &query)?);
            assert_eq!(found.iter().collect::<Vec<_>>(), expected);
            assert_eq!(found, counted_ids(&store, &reader, &query)?);
        }
    }
    // A reader of the note alone sees no names to order by, but the same resources.
    let mut reader = operator();
    reader.grants[0].read = Fields::Selected(vec![note]);
    let query = api::Query {
        search: "edge".into(),
        limit: 25,
        ..query()
    };
    let found: BTreeSet<_> = browsed_ids(&browse_all(&store, &reader, &query)?)
        .into_iter()
        .collect();
    assert_eq!(found, BTreeSet::from([noted, both]));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A page and a presence probe keep a search inside their own bounded statement. Handing
// the matches back as a parameter would cost the whole selection for one row, whether they
// match in a defined value, in a built-in one or by address.
#[test]
fn an_uncounted_search_never_collects_its_matches() -> TestResult {
    const MATCHES: usize = 12;
    const LIMIT: u32 = 2;
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let definition = api::Definition {
        name: "Note".into(),
        kinds: vec![K::Device as i32],
        r#type: api::FieldType::Text as i32,
        searchable: true,
        ..Default::default()
    };
    let Reply::Definitions(saved) = call(&store, &actor, Command::Definition(definition))? else {
        panic!("definitions")
    };
    let note = saved
        .items
        .iter()
        .find(|item| item.name == "Note")
        .ok_or("definition")?
        .id
        .clone();
    for index in 0..MATCHES {
        let write = api::Write {
            kind: K::Device as i32,
            changes: vec![
                text_field("name", &format!("edge {index:02}")),
                text_field(&note, "on the edge"),
            ],
            ..Default::default()
        };
        call(&store, &actor, Command::Write(write))?;
        let address = api::Address {
            address: Some("192.0.2.7".into()),
            ..Default::default()
        };
        call(&store, &actor, Command::Address(address))?;
    }
    store.set_diagnostic_query_inputs_check(|statement, values| {
        for value in values.into_iter().flat_map(|values| values.values()) {
            if let coordinode_core::graph::types::Value::Array(items) = value {
                // The page itself reads one row more to learn whether anything follows.
                assert!(
                    items.len() <= LIMIT as usize + 1,
                    "{} values are handed to {statement}",
                    items.len()
                );
            }
        }
    });
    for search in ["edge", "192.0.2.7"] {
        let query = api::Query {
            search: search.into(),
            limit: LIMIT,
            ..query()
        };
        let page = browse(&store, &actor, query.clone())?;
        assert_eq!((page.items.len(), page.more), (LIMIT as usize, true));
        let Reply::QueryPresence(found) = call(&store, &actor, Command::QueryPresence(query))?
        else {
            panic!("presence")
        };
        assert!(found.present);
    }
    Ok(())
}

// A search combines with the filter by responsibility: a resource found both by its name
// and by a defined value is one candidate, and both ways of matching count.
#[test]
fn a_search_keeps_to_the_responsible_party() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let definition = api::Definition {
        name: "Note".into(),
        kinds: vec![K::Device as i32],
        r#type: api::FieldType::Text as i32,
        searchable: true,
        ..Default::default()
    };
    let Reply::Definitions(saved) = call(&store, &actor, Command::Definition(definition))? else {
        panic!("definitions")
    };
    let note = saved
        .items
        .iter()
        .find(|item| item.name == "Note")
        .ok_or("definition")?
        .id
        .clone();
    let mut owned = Vec::new();
    for (name, text, owner) in [
        ("a edge", "edge", true),
        ("b spine", "edge", true),
        ("c edge", "core", true),
        ("d edge", "edge", false),
        ("e spine", "core", true),
    ] {
        let write = api::Write {
            kind: K::Device as i32,
            changes: vec![text_field("name", name), text_field(&note, text)],
            ..Default::default()
        };
        let Reply::Mutation(created) = call(&store, &actor, Command::Write(write))? else {
            panic!("device")
        };
        let target = created.targets[0].clone();
        if owner {
            if name != "e spine" {
                owned.push(target.asset_id.clone());
            }
            let assignment = api::Responsibility {
                expected: Some(store.asset((&target).try_into()?)?.revision),
                target: Some(target),
                action: api::ResponsibilityAction::Apply as i32,
                changes: vec![api::ResponsibilityAssignment {
                    facet: api::ResponsibilityFacet::ClaimedOwner as i32,
                    mode: api::AssignmentMode::Explicit as i32,
                    party: Some(api::PartyRef {
                        issuer: "company.example".into(),
                        subject: "network".into(),
                        kind: api::PartyKind::Team as i32,
                        name: "Network".into(),
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            };
            let request = api::Request {
                command: Some(Command::Responsibility(assignment)),
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
            };
            store.workspace(&actor, request, 100)?;
        }
    }
    for limit in [1, 25] {
        let query = api::Query {
            search: "edge".into(),
            limit,
            responsibility: Some(api::ResponsibilityFilter {
                facet: api::ResponsibilityFacet::ClaimedOwner as i32,
                issuer: "company.example".into(),
                subject: "network".into(),
            }),
            ..query()
        };
        assert_eq!(browsed_ids(&browse_all(&store, &actor, &query)?), owned);
        assert_eq!(counted_ids(&store, &actor, &query)?, owned);
    }
    Ok(())
}

// A place in the order is a permitted, current identity: a hidden, replaced or removed
// one must not reveal where it would be sorted or silently stand for another resource.
#[test]
fn a_place_must_be_a_current_permitted_resource() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut devices = Vec::new();
    for name in ["alpha", "beta", "gamma", "secret"] {
        devices.push(create(&store, &actor, K::Device, name)?);
    }
    let query = api::Query {
        level_only: true,
        limit: 1,
        ..query()
    };
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        devices[..3]
            .iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    let everything = api::Query {
        limit: 25,
        ..query.clone()
    };
    let listed = browse(&store, &actor, everything)?.items;
    let read = |place: api::ShownResource| {
        browse_after(&store, &restricted, query.clone(), Some(place))
            .map(|page| (browsed_ids(from_ref(&page)), page.more))
    };
    assert_eq!(
        read(shown(&listed[0]))?,
        (vec![devices[1].asset_id.clone()], true)
    );
    assert_eq!(read(shown(&listed[2]))?, (Vec::new(), false));

    let replaced = wire::AssetRef {
        incarnation: devices[1].incarnation.clone(),
        ..devices[0].clone()
    };
    let replaced = api::ShownResource {
        target: Some(replaced),
        ..shown(&listed[0])
    };
    for unknown in [shown(&listed[3]), replaced] {
        assert!(matches!(read(unknown), Err(Error::Expired)));
    }
    let malformed = wire::AssetRef {
        asset_id: "not-an-identity".into(),
        ..devices[0].clone()
    };
    for target in [None, Some(malformed)] {
        let place = api::ShownResource {
            target,
            revision: 1,
        };
        assert!(matches!(read(place), Err(Error::Invalid)));
    }
    // Continuing after the new place of a renamed row would skip everything between.
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(devices[0].clone()),
            expected: Some(listed[0].revision),
            kind: K::Device as i32,
            changes: vec![text_field("name", "omega")],
            ..Default::default()
        }),
    )?;
    assert!(matches!(read(shown(&listed[0])), Err(Error::Expired)));
    let counted = api::Query {
        cursor: Some("1".into()),
        ..query.clone()
    };
    assert!(matches!(
        browse(&store, &restricted, counted),
        Err(Error::Invalid)
    ));
    let missing = Command::Browse(api::Browse::default());
    assert!(matches!(
        call(&store, &restricted, missing),
        Err(Error::Invalid)
    ));
    Ok(())
}

// Topology belongs to counted network pages; asking for it here is a caller error.
#[test]
fn browsing_refuses_network_topology() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let query = api::Query {
        view: api::View::Network as i32,
        network: Some(Box::new(api::NetworkSelection {
            include_topology: true,
            ..Default::default()
        })),
        ..query()
    };
    assert!(matches!(
        browse(&store, &operator(), query),
        Err(Error::Invalid)
    ));
    Ok(())
}

// Names outside the reader's fields must not decide the order, which would disclose them.
#[test]
fn browsing_orders_hidden_names_by_identity() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut expected = Vec::new();
    for name in ["zulu", "alpha", "mike"] {
        expected.push(create(&store, &actor, K::Device, name)?.asset_id);
    }
    expected.sort();
    let mut restricted = operator();
    restricted.grants[0].read = Fields::Selected(vec!["description".into()]);
    let pages = browse_all(
        &store,
        &restricted,
        &api::Query {
            limit: 1,
            ..query()
        },
    )?;
    assert_eq!(browsed_ids(&pages), expected);
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.items)
            .all(|item| item.fields.is_empty())
    );
    Ok(())
}
