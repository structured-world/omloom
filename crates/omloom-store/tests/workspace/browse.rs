//! Uncounted continuation used by the navigator, compared with the counted pages.
use super::projections::child;
use super::*;
use api::{reply::Result as Reply, request::Command};
use std::slice::from_ref;

fn browse(store: &Store, actor: &Context, query: api::Query) -> Result<api::BrowsePage, Error> {
    match call(store, actor, Command::Browse(query))? {
        Reply::BrowsePage(page) => Ok(page),
        _ => Err(Error::Corrupt),
    }
}

/// Every page of a query, following continuations until the end.
fn browse_all(
    store: &Store,
    actor: &Context,
    query: &api::Query,
) -> Result<Vec<api::BrowsePage>, Error> {
    let mut query = query.clone();
    let mut pages = Vec::new();
    loop {
        let page = browse(store, actor, query.clone())?;
        query.cursor = page.next.clone();
        pages.push(page);
        assert!(pages.len() < 1_000, "continuation must advance");
        if query.cursor.is_none() {
            return Ok(pages);
        }
    }
}

fn browsed_ids(pages: &[api::BrowsePage]) -> Vec<String> {
    let targets = pages.iter().flat_map(|page| &page.items);
    targets
        .map(|item| item.target.as_ref().expect("target").asset_id.clone())
        .collect()
}

/// The same selection in the same order as the exact table pages report it.
fn counted_ids(store: &Store, actor: &Context, query: &api::Query) -> Result<Vec<String>, Error> {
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

// A page dropped from memory is read again from its own continuation, without
// replaying the pages before it.
#[test]
fn a_far_page_is_read_again_from_its_own_continuation() -> TestResult {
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
        focus: Some(rack),
        limit: 2,
        ..query()
    };
    let pages = browse_all(&store, &actor, &query)?;
    assert_eq!(pages.len(), 6);
    assert!(pages[5].next.is_none(), "a full last page ends the level");
    let again = browse(
        &store,
        &actor,
        api::Query {
            cursor: pages[3].next.clone(),
            ..query
        },
    )?;
    assert_eq!(again, pages[4]);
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

// A continuation is only a position: it must not survive a change, serve another
// query, or reveal where a resource the reader may not see would be sorted.
#[test]
fn a_continuation_is_bound_to_its_query_and_permission() -> TestResult {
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
    let next = browse(&store, &restricted, query.clone())?
        .next
        .ok_or("continuation")?;
    let after = |cursor: String| api::Query {
        cursor: Some(cursor),
        ..query.clone()
    };
    let shown = &devices[0].asset_id;
    assert!(next.ends_with(shown.as_str()), "{next}");
    let hidden = next.replace(shown.as_str(), &devices[3].asset_id);
    assert!(matches!(
        browse(&store, &restricted, after(hidden)),
        Err(Error::Expired)
    ));
    for malformed in ["", "1", "not-an-identity"] {
        let cursor = next.replace(shown.as_str(), malformed);
        assert!(
            matches!(
                browse(&store, &restricted, after(cursor)),
                Err(Error::Invalid)
            ),
            "{malformed}"
        );
    }
    let mut other = after(next.clone());
    other.descending = true;
    assert!(matches!(
        browse(&store, &restricted, other),
        Err(Error::Expired)
    ));
    // The counted table and the navigator do not accept each other's positions.
    assert!(call(&store, &restricted, Command::Query(after(next.clone()))).is_err());
    create(&store, &actor, K::Site, "Later site")?;
    assert!(matches!(
        browse(&store, &restricted, after(next)),
        Err(Error::Expired)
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
