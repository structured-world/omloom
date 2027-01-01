use super::*;

// Provider-valid names must survive projection rebuilds without weakening workspace input limits.
#[test]
fn provider_names_survive_workspace_projection_and_edits() -> TestResult {
    use api::{reply::Result as Reply, request::Command};
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut asset = asset();
    let name = "N".repeat(4096);
    asset.intended[0].field = Some(text_field("name", &name));
    let target = target(&asset);
    store.save_asset(
        &admit(wire::record::Body::Asset(asset)),
        None,
        "provider",
        100,
    )?;
    let target_wire = store.asset(target)?.target.ok_or("target")?;
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(target_wire.clone()),
            expected: Some(1),
            kind: K::Device as i32,
            changes: vec![text_field("description", "Edited locally")],
            ..Default::default()
        }),
    )?;
    let before = store.usage()?;
    assert_eq!(
        refused_field(call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(target_wire.clone()),
                expected: Some(2),
                kind: K::Device as i32,
                changes: vec![text_field("name", &"x".repeat(161))],
                ..Default::default()
            })
        )),
        (
            "write.changes[0].value".into(),
            FieldReason::TooLong { bytes: 160 }
        )
    );
    assert_eq!(store.usage()?, before);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let Reply::Detail(detail) = call(
        &store,
        &actor,
        Command::Read(api::Read {
            target: Some(target_wire),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail");
    };
    let item = detail.item.ok_or("item")?;
    assert!(item.fields.contains(&text_field("name", &name)));
    assert!(
        item.fields
            .contains(&text_field("description", "Edited locally"))
    );
    Ok(())
}
use api::{reply::Result as Reply, request::Command};

// Address-reference names are derived from the address, without an intent/name record.
#[test]
fn derived_address_names_match_filters_without_disclosing_hidden_addresses() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let device = create(&store, &actor, K::Device, "192.0.2.10")?;
    let mut references = Vec::new();
    for address in ["192.0.2.10", "192.0.2.10", "2001:db8::10"] {
        let Reply::Mutation(result) = call(
            &store,
            &actor,
            Command::Address(api::Address {
                address: Some(address.into()),
                ..Default::default()
            }),
        )?
        else {
            panic!("address")
        };
        references.push(result.targets[0].clone());
    }
    let before = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    for (name, expected) in [
        (
            "192.0.2.10",
            vec![device.clone(), references[0].clone(), references[1].clone()],
        ),
        ("2001:db8::10", vec![references[2].clone()]),
        ("192.0.2.11", vec![]),
    ] {
        let mut q = query();
        q.predicates = vec![api::Predicate {
            field: "name".into(),
            value: Some(text_field("name", name)),
            ..Default::default()
        }];
        q.limit = 1;
        let mut found = Vec::new();
        loop {
            let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
                panic!("page")
            };
            assert_eq!(page.total, expected.len() as u64);
            found.extend(
                page.items
                    .into_iter()
                    .map(|item| item.target.expect("target")),
            );
            if page.next.is_none() {
                break;
            }
            q.cursor = page.next;
        }
        assert_eq!(found.len(), expected.len());
        assert!(expected.iter().all(|target| found.contains(target)));
        q.cursor = None;
        for fields in [vec!["name"], vec!["address"], vec!["name", "address"]] {
            let mut limited = actor.clone();
            limited.grants[0].read =
                Fields::Selected(fields.iter().map(|s| s.to_string()).collect());
            let Reply::Page(page) = call(&store, &limited, Command::Query(q.clone()))? else {
                panic!("page")
            };
            let visible = if fields.len() == 2 {
                expected.len()
            } else if fields == ["name"] && name == "192.0.2.10" {
                1
            } else {
                0
            };
            assert_eq!(page.total, visible as u64, "read fields {fields:?}");
        }
    }
    let mut q = query();
    q.predicates = vec![api::Predicate {
        field: "name".into(),
        value: Some(wire::Field {
            name: "name".into(),
            value: Some(wire::field::Value::Clear(0)),
        }),
        ..Default::default()
    }];
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page")
    };
    assert_eq!(
        page.total, 0,
        "a derived address name is not explicitly cleared"
    );
    assert_eq!(store.usage()?, before);
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    Ok(())
}

// Destination knowledge remains an address fact, never an interface's or service's local address.
#[test]
fn destination_references_do_not_become_local_address_hints() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let service = create(&store, &actor, K::Service, "application")?;
    let interface = child(&store, &actor, &service, K::Interface, "eth0")?;
    let mut destinations = Vec::new();
    for (parent, address, meaning) in [
        (&interface, "192.0.2.10", api::AddressMeaning::Configured),
        (
            &interface,
            "198.51.100.10",
            api::AddressMeaning::Unspecified,
        ),
        (&interface, "203.0.113.20", api::AddressMeaning::Destination),
        (&service, "203.0.113.30", api::AddressMeaning::Destination),
    ] {
        let api::reply::Result::Mutation(created) = store
            .workspace(
                &actor,
                api::Request {
                    working: Some(api::WorkingContext {
                        focus: Some(parent.clone()),
                        expected: Some(store.usage()?.revision),
                        ..Default::default()
                    }),
                    command: Some(Command::Address(api::Address {
                        parent: Some(parent.clone()),
                        address: Some(address.into()),
                        meaning: Some(meaning as i32),
                        ..Default::default()
                    })),
                },
                100,
            )?
            .result
            .ok_or("address result")?
        else {
            panic!("address")
        };
        if meaning == api::AddressMeaning::Destination {
            destinations.push((created.targets[0].clone(), address));
        }
    }
    let mut q = query();
    q.kinds = vec![K::Service as i32, K::Interface as i32];
    q.include_context = true;
    let before = store.usage()?;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(page.contexts.len(), 2);
    for context in page.contexts {
        assert_eq!(
            context.addresses,
            ["192.0.2.10", "198.51.100.10"],
            "remote destinations must not appear as local addresses"
        );
    }
    for (target, address) in destinations {
        let Reply::Detail(detail) = call(
            &store,
            &actor,
            Command::Read(api::Read {
                target: Some(target),
                ..Default::default()
            }),
        )?
        else {
            panic!("destination detail")
        };
        let fields = detail.item.expect("destination fact").fields;
        assert!(fields.contains(&text_field("address", address)));
        assert!(fields.contains(&text_field(
            "meaning",
            api::AddressMeaning::Destination.as_str_name()
        )));
        let mut search = query();
        search.kinds = vec![K::AddressReference as i32];
        search.search = address.into();
        let Reply::Page(found) = call(&store, &actor, Command::Query(search))? else {
            panic!("search")
        };
        assert_eq!(found.total, 1, "the destination remains searchable");
    }
    let mut limited = actor.clone();
    limited.grants[0].read =
        Fields::Selected(vec!["name".into(), "address".into(), "relations".into()]);
    let Reply::Page(hidden) = call(&store, &limited, Command::Query(q))? else {
        panic!("restricted page")
    };
    assert!(
        hidden.contexts.iter().all(|c| c.addresses.is_empty()),
        "classification cannot bypass meaning-field visibility"
    );
    assert_eq!(
        store.usage()?,
        before,
        "hint filtering cannot mutate or remove facts"
    );
    Ok(())
}

// Direct and shared assignments are visible hints only through authorized interface membership.
#[test]
fn membership_address_hints_cover_interfaces_services_and_field_permissions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "space")?;
    let mut expected = Vec::new();
    for index in 0..2 {
        let service = create(&store, &actor, K::Service, &format!("service {index:02}"))?;
        let interface = child(
            &store,
            &actor,
            &service,
            K::Interface,
            &format!("interface {index:02}"),
        )?;
        let Reply::Mutation(created) = call(
            &store,
            &actor,
            Command::Network(api::Network {
                kind: K::IpAddress as i32,
                name: format!("address {index:02}"),
                sharing: api::SharedUse::Exclusive as i32,
                cidr: format!("192.0.2.{}/32", index + 1),
                address_space: Some(space.clone()),
                ..Default::default()
            }),
        )?
        else {
            panic!("allocation")
        };
        let address = created.targets[0].clone();
        call(
            &store,
            &actor,
            Command::Member(api::Member {
                address: Some(address.clone()),
                interface: Some(interface.clone()),
                expected: store.asset(AssetRef::try_from(&address)?)?.revision,
                ..Default::default()
            }),
        )?;
        expected.push((service, interface, format!("192.0.2.{}", index + 1)));
    }
    let Reply::Mutation(created) = call(
        &store,
        &actor,
        Command::Network(api::Network {
            kind: K::IpAddress as i32,
            name: "shared first".into(),
            cidr: "198.51.100.1/32".into(),
            address_space: Some(space.clone()),
            sharing: api::SharedUse::Anycast as i32,
            group_name: "shared".into(),
            ..Default::default()
        }),
    )?
    else {
        panic!("shared address")
    };
    let first = created.targets[0].clone();
    let Reply::Detail(detail) = call(
        &store,
        &actor,
        Command::Read(api::Read {
            target: Some(first.clone()),
            ..Default::default()
        }),
    )?
    else {
        panic!("group")
    };
    let group = detail.group.expect("group");
    call(
        &store,
        &actor,
        Command::Network(api::Network {
            kind: K::IpAddress as i32,
            name: "shared second".into(),
            cidr: "198.51.100.2/32".into(),
            address_space: Some(space),
            group: group.target.clone(),
            expected_group: Some(group.revision),
            sharing: api::SharedUse::Unspecified as i32,
            ..Default::default()
        }),
    )?;
    let group = group.target.expect("group target");
    call(
        &store,
        &actor,
        Command::Member(api::Member {
            address: Some(group.clone()),
            interface: Some(expected[0].1.clone()),
            expected: store.asset(AssetRef::try_from(&group)?)?.revision,
            ..Default::default()
        }),
    )?;
    store.diagnostic_database().persist()?;
    store.diagnostic_database().query_registry().reset();
    let before = store.usage()?;
    let mut pages = Vec::new();
    for kind in [K::Interface, K::Service] {
        let mut q = query();
        q.kinds = vec![kind as i32];
        q.limit = 25;
        q.include_context = true;
        let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
            panic!("page")
        };
        pages.push(page);
    }
    assert_eq!(store.usage()?, before, "projections must not write");
    let plans = store
        .diagnostic_database()
        .query_registry()
        .top_by_impact(usize::MAX);
    for index in [
        "omaddressparticipant_asset_id(asset_id)",
        "omipaddress_group_id(group_id)",
    ] {
        assert!(
            plans
                .iter()
                .any(|q| q.last_plan.as_ref().is_some_and(|p| p.contains(index))),
            "membership hints must use {index}"
        );
    }
    for (index, page) in pages.iter().enumerate() {
        for (service, interface, address) in &expected {
            let target = if index == 0 { interface } else { service };
            let hints = &page
                .contexts
                .iter()
                .find(|c| c.target.as_ref() == Some(target))
                .expect("context")
                .addresses;
            let mut wanted = vec![address.clone()];
            if target
                == (if index == 0 {
                    &expected[0].1
                } else {
                    &expected[0].0
                })
            {
                wanted.extend(["198.51.100.1".into(), "198.51.100.2".into()]);
            }
            assert_eq!(
                hints, &wanted,
                "assignments must be visible at their actual interface and service"
            );
        }
    }
    // Neither an interface-only grant nor hidden network/cidr fields can reveal allocations.
    for hidden in ["network", "cidr", "relations", "group", "asset"] {
        let mut limited = actor.clone();
        limited.grants = vec![Grant {
            scope: if hidden == "asset" {
                Scope::Kinds(vec![K::Service, K::Interface])
            } else {
                Scope::All
            },
            read: Fields::Selected(
                ["name", "relations", "network", "cidr"]
                    .into_iter()
                    .filter(|f| *f != hidden)
                    .map(str::to_owned)
                    .collect(),
            ),
            write: Fields::All,
            writable: true,
        }];
        if hidden == "group" {
            limited.grants[0].scope = Scope::Kinds(vec![K::Service, K::Interface, K::IpAddress]);
        }
        let mut q = query();
        q.kinds = vec![K::Interface as i32];
        q.limit = 25;
        q.include_context = true;
        let Reply::Page(page) = call(&store, &limited, Command::Query(q))? else {
            panic!("limited page")
        };
        for context in page.contexts {
            if hidden == "group" {
                assert!(
                    context
                        .addresses
                        .iter()
                        .all(|ip| !ip.starts_with("198.51.100."))
                );
            } else {
                assert!(
                    context.addresses.is_empty(),
                    "hidden {hidden} leaked an address"
                );
            }
        }
    }
    Ok(())
}

// Domain categories filter before pagination; host labels do not make devices services.
#[test]
fn service_category_does_not_return_hardware() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    create(&store, &actor, K::Device, "ordinary host")?;
    create(&store, &actor, K::Service, "application")?;
    let mut q = query();
    q.view = api::View::Services as i32;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page")
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].kind, K::Service as i32);
    Ok(())
}

pub(super) fn child(
    store: &Store,
    actor: &Context,
    parent: &wire::AssetRef,
    kind: K,
    name: &str,
) -> Result<wire::AssetRef, Error> {
    let result = store
        .workspace(
            actor,
            api::Request {
                working: Some(api::WorkingContext {
                    focus: Some(parent.clone()),
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
                command: Some(Command::Write(api::Write {
                    parent: Some(parent.clone()),
                    kind: kind as i32,
                    changes: vec![text_field("name", name)],
                    ..Default::default()
                })),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)?;
    let Reply::Mutation(m) = result else {
        return Err(Error::Corrupt);
    };
    m.targets.into_iter().next().ok_or(Error::Corrupt)
}

// Large local containers must remain readable and editable through bounded pages.
#[test]
fn dense_container_opens_without_enumerating_its_children() -> TestResult {
    let dir = tempfile::tempdir()?;
    let actor = operator();
    let store = Store::open(dir.path(), policy())?;
    let host = create(&store, &actor, K::Device, "dense host")?;
    let ports = (0..129).map(|i| format!("port {i:03}"));
    create_many(&store, &actor, Some(&host), K::Port, ports, "")?;
    let before = store.usage()?;
    let result = store
        .workspace(
            &actor,
            api::Request {
                working: Some(api::WorkingContext {
                    focus: Some(host.clone()),
                    ..Default::default()
                }),
                command: Some(Command::Read(api::Read {
                    target: Some(host.clone()),
                    ..Default::default()
                })),
            },
            100,
        )?
        .result
        .ok_or("detail")?;
    let Reply::Detail(detail) = result else {
        panic!("detail")
    };
    assert!(detail.relations.len() <= 25);
    let mut seen = std::collections::BTreeSet::new();
    let mut detail = detail;
    loop {
        for relation in &detail.relations {
            assert!(seen.insert(relation.relation_id.clone()));
        }
        let Some(cursor) = detail.relations_next else {
            break;
        };
        let Reply::Detail(next) = store
            .workspace(
                &actor,
                api::Request {
                    working: Some(api::WorkingContext {
                        focus: Some(host.clone()),
                        ..Default::default()
                    }),
                    command: Some(Command::Read(api::Read {
                        target: Some(host.clone()),
                        relations_cursor: Some(cursor),
                        network_cursor: None,
                        accepted_field: None,
                        power_inputs: false,
                    })),
                },
                100,
            )?
            .result
            .ok_or("detail")?
        else {
            panic!("detail")
        };
        assert!(next.host_network.is_empty() && next.current_addresses.is_empty());
        detail = next;
    }
    assert_eq!(seen.len(), 129);
    let mut q = query();
    q.focus = Some(host.clone());
    q.level_only = true;
    q.limit = 25;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page")
    };
    assert_eq!(page.total, 129);
    assert_eq!(page.items.len(), 25);
    assert!(page.next.is_some());
    assert_eq!(store.usage()?, before);
    child(&store, &actor, &host, K::Port, "another port")?;
    Ok(())
}

// Owner hints must follow parents, without hydrating an unselected sibling's contents.
#[test]
fn service_owner_lookup_does_not_read_sibling_resources() -> TestResult {
    use coordinode_core::graph::types::Value;
    let dir = tempfile::tempdir()?;
    let actor = operator();
    let store = Store::open(dir.path(), policy())?;
    let host = create(&store, &actor, K::Device, "host")?;
    let os = child(&store, &actor, &host, K::SoftwareInstallation, "OS")?;
    let service = child(&store, &actor, &os, K::Service, "selected listener")?;
    let sibling = child(&store, &actor, &os, K::Service, "unselected sibling")?;
    // Unrelated corrupt content must not enter this selected resource's projection.
    store.diagnostic_database().execute_cypher_shared(
        "MATCH (n:OmAsset {asset_id:$asset}) SET n.kind=999",
        Some(std::collections::HashMap::from([(
            "asset".into(),
            Value::String(sibling.asset_id.clone()),
        )])),
        None,
        None,
        None,
    )?;
    let mut q = query();
    q.search = "selected listener".into();
    q.include_context = true;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page")
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&service));
    assert_eq!(
        page.contexts[0]
            .owners
            .iter()
            .map(|o| o.name.as_str())
            .collect::<Vec<_>>(),
        vec!["host", "OS"]
    );
    Ok(())
}

// Browsing must not flatten ports into the host list or enumerate a whole subtree.
#[test]
fn level_browse_returns_containers_then_direct_children() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = create(&store, &actor, K::Device, "host")?;
    let port = child(&store, &actor, &host, K::Port, "socket")?;
    let board = child(&store, &actor, &host, K::Device, "board")?;
    child(&store, &actor, &board, K::Port, "nested socket")?;
    let mut q = query();
    q.view = api::View::Hardware as i32;
    q.level_only = true;
    q.limit = 1;
    let before = store.usage()?;
    let Reply::Page(top) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(top.total, 1);
    assert_eq!(top.items[0].target.as_ref(), Some(&host));
    assert!(top.next.is_none());
    q.view = api::View::Network as i32;
    let Reply::Page(network) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(network.total, 0);
    q.view = api::View::Hardware as i32;
    q.roots = vec![host.clone()];
    let Reply::Page(first) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(first.total, 2);
    assert_eq!(first.items[0].target.as_ref(), Some(&board));
    q.cursor = first.next;
    let Reply::Page(second) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(second.items[0].target.as_ref(), Some(&port));
    assert!(second.next.is_none());
    q.cursor = None;
    q.search = "socket".into();
    let Reply::Page(filtered) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.items[0].target.as_ref(), Some(&port));
    q.search.clear();
    q.focus = Some(board.clone());
    let Reply::Page(nested) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page")
    };
    assert_eq!(nested.total, 1);
    assert_eq!(
        nested.items[0].fields[0],
        text_field("name", "nested socket")
    );
    q.focus = Some(port.clone());
    q.roots = vec![board.clone()];
    assert!(matches!(
        call(&store, &actor, Command::Query(q.clone())),
        Err(Error::Denied)
    ));
    q.focus = None;
    assert_eq!(store.usage()?, before);
    // A hidden owner cannot hide an otherwise permitted component or leak its name.
    let mut limited = actor.clone();
    limited.grants[0].scope = Scope::Kinds(vec![K::Port]);
    q.roots.clear();
    q.cursor = None;
    let Reply::Page(visible) = call(&store, &limited, Command::Query(q))? else {
        panic!("page")
    };
    assert_eq!(visible.total, 2);
    Ok(())
}

// Root filtering must keep an authorized child of hidden parents, but exclude
// it when either typed direction has a visible parent, including mixed cases.
#[test]
fn level_browse_preserves_hidden_and_mixed_parent_semantics() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let visible_os = create(&store, &actor, K::SoftwareInstallation, "Visible OS")?;
    let hidden_os = create(&store, &actor, K::SoftwareInstallation, "Hidden OS")?;
    let visible_vm = create(&store, &actor, K::VirtualMachine, "Visible VM")?;
    let hidden_vm = create(&store, &actor, K::VirtualMachine, "Hidden VM")?;
    let forward_owned = child(&store, &actor, &visible_os, K::Service, "Forward owned")?;
    let reverse_owned = child(&store, &actor, &hidden_os, K::Service, "Reverse owned")?;
    let hidden_owned = child(&store, &actor, &hidden_os, K::Service, "Hidden owners only")?;
    let orphan = create(&store, &actor, K::Service, "Unplaced service")?;
    for (service, host) in [
        (&forward_owned, &hidden_vm),
        (&reverse_owned, &visible_vm),
        (&hidden_owned, &hidden_vm),
    ] {
        call(
            &store,
            &actor,
            Command::Relation(api::Relationship {
                relation: Some(wire::Relation {
                    from: Some(service.clone()),
                    to: Some(host.clone()),
                    kind: wire::RelationKind::RunsOn as i32,
                    ..Default::default()
                }),
                remove: false,
            }),
        )?;
    }
    let targets = [
        &visible_os,
        &visible_vm,
        &forward_owned,
        &reverse_owned,
        &hidden_owned,
        &orphan,
    ];
    let mut restricted = actor.clone();
    restricted.grants[0].scope = Scope::Targets(
        targets
            .into_iter()
            .map(AssetRef::try_from)
            .collect::<Result<_, _>>()?,
    );
    let usage = store.usage()?;
    let Reply::Page(page) = call(
        &store,
        &restricted,
        Command::Query(api::Query {
            level_only: true,
            ..query()
        }),
    )?
    else {
        return Err("page".into());
    };
    let actual: std::collections::BTreeSet<_> = page
        .items
        .iter()
        .map(|i| {
            i.target
                .as_ref()
                .map(|t| t.asset_id.as_str())
                .ok_or("target")
        })
        .collect::<Result<_, _>>()?;
    let expected: std::collections::BTreeSet<_> =
        [&visible_os, &visible_vm, &hidden_owned, &orphan]
            .map(|t| t.asset_id.as_str())
            .into();
    assert_eq!(actual, expected);
    assert_eq!(page.total, 4);
    assert_eq!(store.usage()?, usage);
    Ok(())
}

// Looking for the owner of each candidate must not expand the estate again: resources,
// relations and owners are each read by one statement, however many candidates there are.
#[test]
fn level_browse_reads_resources_relations_and_owners_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    store.set_diagnostic_query_check(|db, statement| {
        for (marker, scan, relations) in [
            // A small inventory has its relations read in one pass over their subjects.
            ("o.asset_id AS object", "NodeScan(s:OmAsset", true),
            (
                "AS owner_key",
                "IndexScan(p:OmAsset ON omasset_asset_id(asset_id))",
                false,
            ),
            // A whole small level is one pass over the resources and nothing else.
            ("AS readable", "NodeScan(a:OmAsset", false),
        ] {
            if statement.contains(marker) {
                let plan = db.explain_cypher(statement).expect("browse plan");
                assert!(plan.contains(scan), "{marker} must read by {scan}: {plan}");
                assert_eq!(plan.contains("Traverse("), relations, "{plan}");
            }
        }
    });
    let actor = operator();
    for index in 0..3 {
        let host = create(&store, &actor, K::Device, &format!("host {index}"))?;
        child(&store, &actor, &host, K::Port, &format!("port {index}"))?;
    }
    let db = store.diagnostic_database();
    db.query_registry().reset();
    let before = store.usage()?;
    let mut q = query();
    q.level_only = true;
    q.include_context = true;
    q.omit_host_local = true;
    q.view = api::View::Hardware as i32;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page")
    };
    let mut statements = 0;
    for query in db.query_registry().top_by_impact(usize::MAX) {
        let text = query.canonical_query.to_ascii_lowercase();
        if ["owner_key", "as readable", "o.asset_id as object"]
            .iter()
            .any(|marker| text.contains(marker))
        {
            statements += 1;
            assert_eq!(query.count, 1, "browse execution must not repeat: {text}");
        }
    }
    assert_eq!(
        statements, 3,
        "resources, relations and owners are each read once"
    );
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 3);
    assert_eq!(store.usage()?, before);
    Ok(())
}

// The inventory quota counts a resource once, whatever values it carries, its relation
// once however it is stored, and the owner and operator it inherits from its parent.
#[test]
fn the_inventory_quota_counts_each_accepted_fact_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let inventory = || -> Result<u64, Error> {
        Ok(store.usage()?.rows[omloom_store::Class::Inventory as usize])
    };
    let empty = inventory()?;
    let host = create(&store, &actor, K::Device, "host")?;
    assert_eq!(inventory()?, empty + 1);
    let other = create(&store, &actor, K::Device, "other")?;
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(host.clone()),
                to: Some(other),
                kind: wire::RelationKind::Contains as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    assert_eq!(inventory()?, empty + 3);
    child(&store, &actor, &host, K::Port, "port")?;
    assert_eq!(inventory()?, empty + 7);
    Ok(())
}

// A probe for a relation of one candidate must find that candidate by its key. Naming only
// the outer variable makes the probe read the whole inventory again for every candidate,
// so a list of a thousand resources takes minutes.
#[test]
fn probes_of_a_candidate_never_read_the_whole_inventory() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = create(&store, &actor, K::Device, "host")?;
    child(&store, &actor, &host, K::Port, "port")?;
    let space = create(&store, &actor, K::AddressSpace, "space")?;
    let Reply::Mutation(prefix) = call(
        &store,
        &actor,
        Command::Network(api::Network {
            kind: K::Prefix as i32,
            cidr: "192.0.2.0/24".into(),
            address_space: Some(space),
            sharing: api::SharedUse::Exclusive as i32,
            ..Default::default()
        }),
    )?
    else {
        panic!("prefix")
    };
    let registry = store.diagnostic_database().query_registry();
    let unplaced = api::Query {
        unplaced: true,
        ..query()
    };
    let reads = [
        ("INSTALLED_IN", Command::Query(unplaced.clone())),
        (
            "MEMBER_OF",
            Command::Query(api::Query {
                roots: prefix.targets,
                ..unplaced
            }),
        ),
        (
            "HAS_PORT",
            Command::Browse(api::Browse {
                query: Some(api::Query {
                    level_only: true,
                    responsibility: Some(api::ResponsibilityFilter {
                        facet: api::ResponsibilityFacet::ClaimedOwner as i32,
                        issuer: "company.example".into(),
                        subject: "nobody".into(),
                    }),
                    ..query()
                }),
                after: None,
            }),
        ),
    ];
    for (relation, read) in reads {
        registry.reset();
        call(&store, &actor, read)?;
        let mut probes = 0;
        for executed in registry.top_by_impact(usize::MAX) {
            let plan = executed.last_plan.unwrap_or_default();
            if !plan.contains("ExistsSubplan") || !plan.contains(relation) {
                continue;
            }
            probes += 1;
            // Only the steps of a probe are printed with their fields in braces.
            assert!(
                !plan.contains("NodeScan {"),
                "{relation} is probed by a scan: {plan}"
            );
        }
        assert!(probes > 0, "{relation} must be probed");
    }
    Ok(())
}

// Count/page projections preserve empty results, duplicate sort values,
// descending order and cursor continuation without incidental writes.
#[test]
fn total_and_page_keep_empty_results_and_stable_ties() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut expected = Vec::new();
    for name in ["beta", "alpha", "beta"] {
        let target = create(&store, &actor, K::Device, name)?;
        expected.push((name.to_owned(), target.asset_id));
    }
    expected.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let before = store.usage()?;
    let mut q = query();
    q.level_only = true;
    q.view = api::View::Hardware as i32;
    q.limit = 1;
    q.descending = true;
    let mut actual = Vec::new();
    loop {
        let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
            return Err("page".into());
        };
        assert_eq!(page.total, 3);
        assert_eq!(page.items.len(), 1);
        actual.push(
            page.items[0]
                .target
                .as_ref()
                .ok_or("target")?
                .asset_id
                .clone(),
        );
        q.cursor = page.next;
        if q.cursor.is_none() {
            break;
        }
        assert!(actual.len() < 3, "cursor must advance");
    }
    assert_eq!(
        actual,
        expected.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    );
    q.search = "no resource matches this text".into();
    q.cursor = None;
    let Reply::Page(empty) = call(&store, &actor, Command::Query(q))? else {
        return Err("empty page".into());
    };
    assert_eq!(empty.total, 0);
    assert!(empty.items.is_empty());
    assert!(empty.next.is_none());
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A level wider than its page counts every host, shows one page and never their ports.
#[test]
fn level_browse_counts_all_hosts_and_shows_one_page() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    for index in 0..3 {
        let host = create(&store, &actor, K::Device, &format!("host {index}"))?;
        child(&store, &actor, &host, K::Port, &format!("port {index}"))?;
    }
    let before = store.usage()?;
    let mut q = query();
    q.limit = 2;
    q.view = api::View::Hardware as i32;
    q.level_only = true;
    q.include_context = true;
    q.omit_host_local = true;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page")
    };
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 2);
    assert!(page.next.is_some());
    assert!(page.items.iter().all(|item| item.kind == K::Device as i32));
    assert!(
        page.contexts
            .iter()
            .all(|context| context.addresses.is_empty())
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Owner labels must not trigger address traversal through ancestors and sibling services.
#[test]
fn bounded_owner_and_address_projection_disambiguates_services() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut services = Vec::new();
    for (name, ip) in [("first", "192.0.2.10"), ("second", "198.51.100.10")] {
        let host = create(&store, &actor, K::Device, name)?;
        let os = child(
            &store,
            &actor,
            &host,
            K::SoftwareInstallation,
            &format!("{name} OS"),
        )?;
        let service = child(&store, &actor, &os, K::Service, "nginx")?;
        let iface = child(&store, &actor, &os, K::Interface, "eth0")?;
        store.workspace(
            &actor,
            api::Request {
                working: Some(api::WorkingContext {
                    focus: Some(iface.clone()),
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
                command: Some(Command::Address(api::Address {
                    parent: Some(iface),
                    address: Some(ip.into()),
                    ..Default::default()
                })),
            },
            100,
        )?;
        services.push(service);
    }
    let before = store.usage()?;
    let mut q = query();
    q.view = api::View::Services as i32;
    q.kinds = vec![K::Service as i32];
    q.include_context = true;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(page.total, 2);
    for (i, service) in services.iter().enumerate() {
        let c = page
            .contexts
            .iter()
            .find(|c| c.target.as_ref() == Some(service))
            .ok_or("context")?;
        assert_eq!(
            c.owners.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(),
            if i == 0 {
                vec!["first", "first OS"]
            } else {
                vec!["second", "second OS"]
            }
        );
        assert!(c.addresses.is_empty());
    }
    assert_eq!(store.usage()?, before);
    let mut restricted = actor.clone();
    restricted.grants[0].scope = Scope::Kinds(vec![K::Service]);
    let Reply::Page(page) = call(&store, &restricted, Command::Query(q))? else {
        panic!("page");
    };
    assert!(
        page.contexts
            .iter()
            .all(|c| c.owners.is_empty() && c.addresses.is_empty())
    );
    Ok(())
}

// Local address suppression happens before the count and page limit, preserving LAN addresses.
#[test]
fn ordinary_projection_omits_host_local_before_pagination() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    for address in [
        "127.0.0.1",
        "127.10.20.30",
        "::1",
        "169.254.1.2",
        "fe80::1",
        "192.168.1.5",
        "2001:db8::1",
    ] {
        call(
            &store,
            &actor,
            Command::Address(api::Address {
                address: Some(address.into()),
                ..Default::default()
            }),
        )?;
    }
    let mut q = query();
    q.omit_host_local = true;
    q.limit = 1;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert!(page.next.is_some());
    q.cursor = page.next;
    let Reply::Page(last) = call(&store, &actor, Command::Query(q))? else {
        panic!("page");
    };
    assert_eq!(last.total, 2);
    assert_eq!(last.items.len(), 1);
    assert!(last.next.is_none());
    Ok(())
}

// A distributed logical service may have several owners, without inventing a containment chain.
#[test]
fn shared_service_context_preserves_multiple_owners() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let service = create(&store, &actor, K::Service, "shared service")?;
    for name in ["first host", "second host"] {
        let host = create(&store, &actor, K::Device, name)?;
        call(
            &store,
            &actor,
            Command::Relation(api::Relationship {
                relation: Some(wire::Relation {
                    from: Some(service.clone()),
                    to: Some(host),
                    kind: wire::RelationKind::RunsOn as i32,
                    ..Default::default()
                }),
                remove: false,
            }),
        )?;
    }
    let mut q = query();
    q.kinds = vec![K::Service as i32];
    q.include_context = true;
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page");
    };
    assert_eq!(page.contexts.len(), 1);
    assert!(page.contexts[0].owners.is_empty());
    assert_eq!(page.contexts[0].alternative_owners.len(), 2);
    Ok(())
}

// Only an explicitly qualified OS installation is a hypervisor, independently of hardware.
#[test]
fn virtualization_requires_an_explicit_host_role() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    create(&store, &actor, K::Device, "workstation with Docker")?;
    create(&store, &actor, K::Storage, "unrelated storage")?;
    let host = create(
        &store,
        &actor,
        K::SoftwareInstallation,
        "virtualization host",
    )?;
    create(&store, &actor, K::VirtualMachine, "guest")?;
    let mut q = query();
    q.view = api::View::Virtualization as i32;
    let Reply::Page(before) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(before.total, 1);
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(host.clone()),
            expected: Some(1),
            kind: K::SoftwareInstallation as i32,
            changes: vec![text_field(
                "virtualization_role",
                "VIRTUALIZATION_ROLE_HYPERVISOR",
            )],
            ..Default::default()
        }),
    )?;
    let Reply::Page(after) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(after.total, 2);
    assert!(after.items.iter().any(|i| i.target.as_ref() == Some(&host)));
    // A full-intent writer must preserve the role projection on an unrelated edit.
    let target = AssetRef::try_from(&host)?;
    let mut accepted = store.asset(target)?;
    accepted.intended.push(wire::IntendedField {
        field: Some(text_field("description", "updated description")),
        authority_id: accepted.intended[0].authority_id.clone(),
    });
    let expected = accepted.revision;
    let record = admit(wire::record::Body::Asset(accepted));
    store.save_asset(&record, Some(expected), "operator", 200)?;
    let Reply::Page(edited) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(edited.total, 2);
    assert!(
        edited
            .items
            .iter()
            .any(|i| i.target.as_ref() == Some(&host))
    );
    let unchanged = store.usage()?;
    store.save_asset(&record, Some(expected + 1), "operator", 201)?;
    assert_eq!(store.usage()?, unchanged);
    let mut accepted = store.asset(target)?;
    let expected = accepted.revision;
    accepted.intended.retain(|value| {
        value
            .field
            .as_ref()
            .is_none_or(|f| f.name != "virtualization_role")
    });
    store.save_asset(
        &admit(wire::record::Body::Asset(accepted)),
        Some(expected),
        "operator",
        202,
    )?;
    let Reply::Page(cleared) = call(&store, &actor, Command::Query(q))? else {
        panic!("page");
    };
    assert_eq!(cleared.total, 1);
    Ok(())
}
