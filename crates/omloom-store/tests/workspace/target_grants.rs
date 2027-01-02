//! Reads of a person whose grants name their resources one by one.
use super::*;
use api::{reply::Result as Reply, request::Command};
use omloom_contracts::ids::{AssetId, IncarnationId};

/// More resources than one grant of a real person names, far beyond a single comparison list.
const MANY: usize = 1_101;

fn grant(targets: Vec<AssetRef>, read: Fields) -> Grant {
    Grant {
        scope: Scope::Targets(targets),
        read,
        write: Fields::Selected(Vec::new()),
        writable: false,
    }
}

fn reader(grants: Vec<Grant>) -> Context {
    Context {
        grants,
        ..operator()
    }
}

fn refs(targets: &[wire::AssetRef]) -> Result<Vec<AssetRef>, omloom_contracts::Error> {
    targets.iter().map(AssetRef::try_from).collect()
}

/// These resources among others that are no longer there, as a grant of `length` targets.
pub(super) fn among_absent(present: &[AssetRef], length: usize) -> Vec<AssetRef> {
    let mut targets = present.to_vec();
    targets.resize_with(length, || AssetRef {
        asset: AssetId::generate(),
        incarnation: IncarnationId::generate(),
    });
    targets
}

fn devices(search: &str) -> api::Query {
    api::Query {
        kinds: vec![K::Device as i32],
        search: search.into(),
        columns: vec!["name".into(), "description".into()],
        sort: "name".into(),
        limit: 10,
        ..Default::default()
    }
}

/// The result on every counted page, with the total that the pages agree on.
fn counted(
    store: &Store,
    actor: &Context,
    mut query: api::Query,
) -> Result<(Vec<api::Item>, u64), Error> {
    let mut found = Vec::new();
    let mut total = None;
    loop {
        let Reply::Page(page) = call(store, actor, Command::Query(query.clone()))? else {
            return Err(Error::Corrupt);
        };
        assert_eq!(*total.get_or_insert(page.total), page.total);
        found.extend(page.items);
        query.cursor = page.next;
        if query.cursor.is_none() {
            return Ok((found, page.total));
        }
    }
}

/// The result on every uncounted page.
fn browsed(store: &Store, actor: &Context, query: &api::Query) -> Result<Vec<api::Item>, Error> {
    let mut found: Vec<api::Item> = Vec::new();
    loop {
        let browse = api::Browse {
            query: Some(query.clone()),
            after: found.last().map(|item| api::ShownResource {
                target: item.target.clone(),
                revision: item.revision,
            }),
            scope: None,
        };
        let Reply::BrowsePage(page) = call(store, actor, Command::Browse(browse))? else {
            return Err(Error::Corrupt);
        };
        found.extend(page.items);
        if !page.more {
            return Ok(found);
        }
    }
}

fn targets(items: &[api::Item]) -> Vec<wire::AssetRef> {
    let targets = items.iter().filter_map(|item| item.target.clone());
    targets.collect()
}

/// Both ways of paging give these resources in this order, and the count agrees.
fn assert_lists(store: &Store, actor: &Context, expected: &[wire::AssetRef]) -> TestResult {
    let (items, total) = counted(store, actor, devices(""))?;
    assert_eq!(targets(&items), expected);
    assert_eq!(total, expected.len() as u64);
    assert_eq!(targets(&browsed(store, actor, &devices(""))?), expected);
    Ok(())
}

// A grant of many named resources reads like the same resources in several grants: every
// permitted one once, none of the others, and no failure that grows with the grant. A
// resource withdrawn from it is gone at once, and an empty grant shows nothing.
#[test]
fn a_grant_of_a_thousand_targets_reads_like_smaller_ones() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let names = (0..30).map(|index| format!("host {index:02}"));
    let hosts = create_many(&store, &operator(), None, K::Device, names, "")?;
    let permitted = among_absent(&refs(&hosts[..25])?, MANY);

    let several = permitted.chunks(36);
    let several = several.map(|part| grant(part.to_vec(), Fields::All));
    assert_lists(&store, &reader(several.collect()), &hosts[..25])?;
    let single = |targets| reader(vec![grant(targets, Fields::All)]);
    assert_lists(&store, &single(permitted.clone()), &hosts[..25])?;

    assert_lists(&store, &single(permitted[1..].to_vec()), &hosts[1..25])?;
    assert_lists(&store, &single(permitted[25..].to_vec()), &[])?;
    assert_lists(&store, &single(Vec::new()), &[])?;
    Ok(())
}

// Every length around the size of a comparison list finds the first, the last and every
// other named resource: an interval must neither lose its border nor take in a neighbour.
#[test]
fn every_length_of_a_grant_keeps_its_borders() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let names = (0..100).map(|index| format!("host {index:03}"));
    let hosts = create_many(&store, &operator(), None, K::Device, names, "")?;
    let all = refs(&hosts)?;
    for length in [1, 2, 31, 32, 33, 64, 65, 97] {
        let actor = reader(vec![grant(all[..length].to_vec(), Fields::All)]);
        let query = api::Query {
            limit: 100,
            ..devices("")
        };
        let (items, total) = counted(&store, &actor, query)?;
        assert_eq!(targets(&items), hosts[..length], "{length}");
        assert_eq!(total, length as u64);
    }
    Ok(())
}

// A grant names one incarnation. Neither an earlier one of the resource nor the identity of
// one named resource together with the incarnation of another gives access.
#[test]
fn a_long_grant_keeps_each_identity_with_its_incarnation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let names = (0..3).map(|index| format!("host {index}"));
    let hosts = create_many(&store, &operator(), None, K::Device, names, "")?;
    let [first, second, third] = refs(&hosts)?[..] else {
        return Err("three hosts".into());
    };
    let crossed = AssetRef {
        incarnation: second.incarnation,
        ..first
    };
    let crossed_back = AssetRef {
        incarnation: first.incarnation,
        ..second
    };
    let earlier = AssetRef {
        incarnation: IncarnationId::generate(),
        ..third
    };
    let named = among_absent(&[crossed, crossed_back, earlier], MANY);
    assert_lists(
        &store,
        &reader(vec![grant(named.clone(), Fields::All)]),
        &[],
    )?;

    // The current incarnation counts even beside an earlier one of the same resource.
    let named = [named, vec![third]].concat();
    assert_lists(
        &store,
        &reader(vec![grant(named, Fields::All)]),
        &hosts[2..],
    )?;
    Ok(())
}

// A long grant that reads only names adds nothing to the resources another grant shows in
// full: a description stays hidden in the row and is not found by its text.
#[test]
fn a_long_grant_keeps_its_fields() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let names = (0..4).map(|index| format!("host {index}"));
    let hosts = create_many(&store, &operator(), None, K::Device, names, "ledger")?;
    let all = refs(&hosts)?;
    let named = |fields: &[&str]| Fields::Selected(fields.iter().map(|f| (*f).into()).collect());
    let actor = reader(vec![
        grant(among_absent(&all[..3], MANY), named(&["name"])),
        grant(
            among_absent(&all[2..3], MANY),
            named(&["name", "description"]),
        ),
    ]);
    assert_lists(&store, &actor, &hosts[..3])?;
    let (items, _) = counted(&store, &actor, devices(""))?;
    let described: Vec<_> = items
        .iter()
        .map(|item| item.fields.iter().any(|field| field.name == "description"))
        .collect();
    assert_eq!(described, [false, false, true]);

    assert_eq!(
        targets(&counted(&store, &actor, devices("ledger"))?.0),
        hosts[2..3]
    );
    assert_eq!(
        targets(&browsed(&store, &actor, &devices("ledger"))?),
        hosts[2..3]
    );
    assert_eq!(
        targets(&counted(&store, &actor, devices("host"))?.0),
        hosts[..3]
    );
    Ok(())
}

// A read that needs more memory than one statement may take is refused as such, and the
// store goes on to answer the next one.
#[test]
fn a_long_grant_beyond_the_memory_of_a_statement_is_refused() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let names = (0..300).map(|index| format!("host {index:03}"));
    let hosts = create_many(&store, &operator(), None, K::Device, names, "")?;
    let all = refs(&hosts)?;
    drop(store);
    let actor = reader(vec![grant(among_absent(&all, MANY), Fields::All)]);
    let store = Store::open_with_query_memory(dir.path(), policy(), 256 * 1_024)?;
    let refused = counted(&store, &actor, devices(""));
    assert!(matches!(refused, Err(Error::Limit)), "{refused:?}");
    let read = api::Read {
        target: Some(hosts[7].clone()),
        ..Default::default()
    };
    let Reply::Detail(detail) = call(&store, &actor, Command::Read(read))? else {
        return Err("detail".into());
    };
    let shown = detail.item.and_then(|item| item.target);
    assert_eq!(shown.as_ref(), Some(&hosts[7]));
    Ok(())
}
