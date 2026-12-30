//! Where a table page says its requested roots and focus are.
use super::physical::{install_component, position_fixture};
use super::projections::child;
use super::software::link;
use super::*;
use api::{reply::Result as Reply, request::Command};

fn page(store: &Store, actor: &Context, query: api::Query) -> Result<api::Page, Error> {
    match call(store, actor, Command::Query(query))? {
        Reply::Page(page) => Ok(page),
        _ => Err(Error::Corrupt),
    }
}

fn names(path: &api::ResourcePath) -> Vec<&str> {
    let resources = path.resources.iter();
    resources.map(|resource| resource.name.as_str()).collect()
}

fn located(roots: &[&wire::AssetRef], focus: Option<&wire::AssetRef>) -> api::Query {
    api::Query {
        roots: roots.iter().map(|root| (*root).clone()).collect(),
        focus: focus.cloned(),
        level_only: true,
        include_context: true,
        ..query()
    }
}

// Reaching a port deep in a chassis must name every place on the way, and a selection must
// name its roots even when it lists nothing.
#[test]
fn a_page_names_the_way_to_its_focus_and_roots() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let site = create(&store, &actor, K::Site, "Kyiv")?;
    let rack = child(&store, &actor, &site, K::Rack, "R07")?;
    let chassis = child(&store, &actor, &rack, K::Device, "core-01")?;
    let slot = position_fixture(
        &store,
        &actor,
        chassis.clone(),
        "slot-6",
        api::PhysicalComponentKind::LineCard,
    )?;
    let card = create(&store, &actor, K::PhysicalComponent, "LC-06")?;
    install_component(&store, &actor, slot, card.clone())?;
    let port = child(&store, &actor, &card, K::Port, "31")?;

    let whole = ["Kyiv", "R07", "core-01", "slot-6", "LC-06", "31"];
    let shown = page(&store, &actor, located(&[], Some(&port)))?;
    assert!(shown.items.is_empty() && shown.root_paths.is_empty());
    let path = shown.focus_path.expect("focus");
    assert_eq!(names(&path), whole);
    let last = path.resources.last().expect("itself");
    assert_eq!(last.target.as_ref(), Some(&port));
    assert_eq!(last.kind, K::Port as i32);

    let shown = page(&store, &actor, located(&[&rack], Some(&port)))?;
    assert_eq!(names(&shown.focus_path.expect("focus")), whole[1..]);
    assert_eq!(names(&shown.root_paths[0]), whole[..2]);

    let shown = page(&store, &actor, located(&[&port, &rack], None))?;
    let roots: Vec<_> = shown.root_paths.iter().map(names).collect();
    assert_eq!(roots, [&whole[..], &whole[..2]], "in request order");
    assert_eq!(shown.focus_path, None);

    let plain = api::Query {
        include_context: false,
        ..located(&[&rack], Some(&port))
    };
    let shown = page(&store, &actor, plain)?;
    assert!(shown.root_paths.is_empty() && shown.focus_path.is_none());
    Ok(())
}

// Shared ancestors are encoded once per root. Even the empty page must fit the transport,
// and adding children must leave room for an item and its continuation.
#[test]
fn deep_root_paths_fit_empty_and_nonempty_pages() -> TestResult {
    use prost::Message;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let name = "n".repeat(160);
    let mut parent = create(&store, &actor, K::Site, &name)?;
    for _ in 0..14 {
        parent = child(&store, &actor, &parent, K::Location, &name)?;
    }
    let description = "d".repeat(2048);
    let mut roots = Vec::new();
    for _ in 0..MAX_BULK {
        let write = api::Write {
            parent: Some(parent.clone()),
            kind: K::Device as i32,
            changes: vec![
                text_field("name", &name),
                text_field("description", &description),
            ],
            ..Default::default()
        };
        let Reply::Mutation(created) = call(&store, &actor, Command::Write(write))? else {
            return Err(Error::Corrupt.into());
        };
        roots.push(created.targets[0].clone());
    }
    let mut selection = located(&roots.iter().collect::<Vec<_>>(), None);
    selection.limit = 1;
    let check = |page: api::Page| {
        assert_eq!(page.root_paths.len(), roots.len());
        for (path, target) in page.root_paths.iter().zip(&roots) {
            let last = path.resources.last().expect("root");
            assert_eq!(last.target.as_ref(), Some(target));
            assert_eq!(last.name, name);
            assert_eq!(last.description, description);
            assert_eq!(
                path.resources.iter().rev().nth(1).unwrap().target.as_ref(),
                Some(&parent)
            );
        }
        let reply = api::Reply {
            result: Some(Reply::Page(page)),
        };
        assert!(
            reply.encoded_len() <= MAX_REPLY_BYTES,
            "{} bytes",
            reply.encoded_len()
        );
    };
    let empty = page(&store, &actor, selection.clone())?;
    assert_eq!(empty.total, 0);
    check(empty);
    for (index, root) in roots.iter().take(2).enumerate() {
        child(&store, &actor, root, K::Port, &format!("port-{index}"))?;
    }
    let before = store.usage()?;
    let first = page(&store, &actor, selection.clone())?;
    assert_eq!(first.total, 2);
    assert_eq!(first.items.len(), 1);
    selection.cursor = Some(first.next.clone().expect("next page"));
    let first_target = first.items[0].target.clone();
    check(first);
    let last = page(&store, &actor, selection)?;
    assert_eq!(last.items.len(), 1);
    assert_ne!(last.items[0].target, first_target);
    assert!(last.next.is_none());
    check(last);
    assert_eq!(before, store.usage()?);
    Ok(())
}

// The largest selection of the deepest places has no ancestor in common, and its focus is one
// place more. It is a valid question, so its size must not refuse the page.
#[test]
fn separate_deep_roots_and_a_focus_fit_one_page() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut roots = Vec::new();
    for index in 0..MAX_BULK {
        let mut place = create(&store, &actor, K::Site, &format!("site-{index}"))?;
        for _ in 0..14 {
            place = child(&store, &actor, &place, K::Location, "room")?;
        }
        roots.push(child(&store, &actor, &place, K::Device, "edge")?);
    }
    let port = child(&store, &actor, &roots[0], K::Port, "31")?;
    let selection = located(&roots.iter().collect::<Vec<_>>(), Some(&port));
    let shown = page(&store, &actor, selection)?;
    assert_eq!(shown.root_paths.len(), roots.len());
    for (path, root) in shown.root_paths.iter().zip(&roots) {
        assert_eq!(path.resources.last().unwrap().target.as_ref(), Some(root));
        assert!(names(path).ends_with(&["room", "edge"]));
    }
    assert_eq!(names(&shown.focus_path.expect("focus")), ["edge", "31"]);
    Ok(())
}

// Ports of two switches share a label, so an opened port must name its own switch exactly.
#[test]
fn an_opened_resource_names_its_own_owner() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let site = create(&store, &actor, K::Site, "Kyiv")?;
    for name in ["spine-01", "spine-02"] {
        let switch = child(&store, &actor, &site, K::Device, name)?;
        let port = child(&store, &actor, &switch, K::Port, "Gi1/0/24")?;
        let read = api::Read {
            target: Some(port),
            ..Default::default()
        };
        let Reply::Detail(detail) = call(&store, &actor, Command::Read(read))? else {
            return Err(Error::Corrupt.into());
        };
        let path = detail.path.expect("path");
        assert_eq!(names(&path), ["Kyiv", name, "Gi1/0/24"]);
        assert_eq!(path.resources[1].target.as_ref(), Some(&switch));
    }
    Ok(())
}

// A resource that several owners share has no single way to it.
#[test]
fn a_shared_resource_claims_no_single_owner() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let system = create(&store, &actor, K::SoftwareInstallation, "Debian")?;
    let guest = create(&store, &actor, K::VirtualMachine, "vm-1")?;
    let service = child(&store, &actor, &system, K::Service, "shared")?;
    link(&store, &service, &guest, wire::RelationKind::RunsOn)?;
    let shown = page(&store, &actor, located(&[], Some(&service)))?;
    assert_eq!(names(&shown.focus_path.expect("focus")), ["shared"]);
    Ok(())
}

// A hidden owner ends the way without a trace, and a hidden own name stays empty.
#[test]
fn a_path_starts_after_a_hidden_owner() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let site = create(&store, &actor, K::Site, "Kyiv")?;
    let rack = child(&store, &actor, &site, K::Rack, "R07")?;
    let host = child(&store, &actor, &rack, K::Device, "edge-07")?;
    let port = child(&store, &actor, &host, K::Port, "31")?;
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        [&site, &host, &port]
            .into_iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    let shown = page(&store, &restricted, located(&[], Some(&port)))?;
    assert_eq!(
        names(&shown.focus_path.expect("focus")),
        ["edge-07", "31"],
        "the site beyond the hidden rack would disclose it"
    );
    assert!(matches!(
        page(&store, &restricted, located(&[], Some(&rack))),
        Err(Error::Denied)
    ));

    restricted.grants[0].read = Fields::Selected(vec!["description".into(), "relations".into()]);
    let shown = page(&store, &restricted, located(&[], Some(&port)))?;
    let path = shown.focus_path.expect("focus");
    assert_eq!(names(&path), [""]);
    assert_eq!(path.resources[0].target.as_ref(), Some(&port));
    Ok(())
}
