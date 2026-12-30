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
