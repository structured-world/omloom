use super::*;
use api::{reply::Result as Reply, request::Command};

// Retired device roles remain explicitly removable without allowing new roles or bypassing grants/CAS.
#[test]
fn legacy_device_role_can_be_cleared_but_never_assigned() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut old = asset();
    old.intended.push(wire::IntendedField {
        field: Some(text_field(
            "virtualization_role",
            "VIRTUALIZATION_ROLE_HYPERVISOR",
        )),
        authority_id: old.intended[0].authority_id.clone(),
    });
    let target = old.target.clone().ok_or("target")?;
    store.save_asset(
        &admit(wire::record::Body::Asset(old)),
        None,
        "provider",
        100,
    )?;
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let actions = |context: &Context| -> Result<api::Actions, Error> {
        let Reply::Actions(actions) = within(
            &store,
            context,
            focused(&store, &target)?,
            Command::Prepare(api::Prepare::default()),
        )?
        else {
            return Err(Error::Corrupt);
        };
        Ok(actions)
    };
    assert!(
        actions(&actor)?
            .fields
            .iter()
            .any(|f| f == "virtualization_role")
    );
    let mut hidden = actor.clone();
    hidden.grants[0].read = Fields::Selected(vec!["name".into()]);
    assert!(
        !actions(&hidden)?
            .fields
            .iter()
            .any(|f| f == "virtualization_role")
    );
    let mut denied = actor.clone();
    denied.grants[0].write = Fields::Selected(vec!["name".into()]);
    assert!(
        !actions(&denied)?
            .fields
            .iter()
            .any(|f| f == "virtualization_role")
    );
    let clear = wire::Field {
        name: "virtualization_role".into(),
        value: Some(wire::field::Value::Clear(wire::NullValue::NullValue as i32)),
    };
    let write = api::Write {
        target: Some(target.clone()),
        expected: Some(1),
        kind: K::Device as i32,
        changes: vec![clear.clone()],
        ..Default::default()
    };
    let clean = create(&store, &actor, K::Device, "No retired role")?;
    let before = store.usage()?;
    let mut absent = write.clone();
    absent.target = Some(clean);
    assert!(matches!(
        call(&store, &actor, Command::Write(absent)),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        call(&store, &denied, Command::Write(write.clone())),
        Err(Error::Denied)
    ));
    let mut stale = write.clone();
    stale.expected = Some(0);
    assert!(matches!(
        call(&store, &actor, Command::Write(stale)),
        Err(Error::Conflict)
    ));
    let mut assign = write.clone();
    assign.changes = vec![text_field(
        "virtualization_role",
        "VIRTUALIZATION_ROLE_HYPERVISOR",
    )];
    assert_eq!(
        refused_field(call(&store, &actor, Command::Write(assign))),
        ("write.changes[0].value".into(), FieldReason::NotApplicable)
    );
    assert!(matches!(
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                kind: K::Device as i32,
                changes: vec![text_field("name", "new"), clear.clone()],
                ..Default::default()
            })
        ),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    call(&store, &actor, Command::Write(write.clone()))?;
    let fields = detail(&store, &actor, &target)?.item.ok_or("item")?.fields;
    assert!(fields.contains(&clear));
    assert!(fields.contains(&text_field("name", "host")));
    assert!(
        !actions(&actor)?
            .fields
            .iter()
            .any(|f| f == "virtualization_role")
    );
    let after = store.usage()?;
    let mut repeat = write;
    repeat.expected = Some(2);
    call(&store, &actor, Command::Write(repeat))?;
    assert_eq!(store.usage()?, after);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let accepted = store.asset(AssetRef::try_from(&target)?)?;
    assert_eq!(accepted.revision, 2);
    assert!(
        accepted
            .intended
            .iter()
            .any(|f| f.field.as_ref() == Some(&clear))
    );
    Ok(())
}

// New placement choices require a readable enabled role; retiring the role cannot prevent removal.
#[test]
fn relationship_preparation_requires_an_eligible_hypervisor_but_removal_does_not() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = create(&store, &actor, K::SoftwareInstallation, "OS")?;
    let guest = create(&store, &actor, K::VirtualMachine, "Guest")?;
    let prepare = |context: &Context| -> Result<api::Actions, Error> {
        let Reply::Actions(actions) = call(
            &store,
            context,
            Command::Prepare(api::Prepare {
                from: Some(guest.clone()),
                to: Some(host.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err(Error::Corrupt);
        };
        Ok(actions)
    };
    let runs_on = wire::RelationKind::RunsOn as i32;
    let before = store.usage()?;
    assert!(!prepare(&actor)?.relationships.contains(&runs_on));
    assert_eq!(store.usage()?, before);
    for (role, expected) in [
        ("VIRTUALIZATION_ROLE_NOT_HYPERVISOR", false),
        ("VIRTUALIZATION_ROLE_HYPERVISOR", true),
    ] {
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(host.clone()),
                expected: Some(store.asset(AssetRef::try_from(&host)?)?.revision),
                kind: K::SoftwareInstallation as i32,
                changes: vec![text_field("virtualization_role", role)],
                ..Default::default()
            }),
        )?;
        let before = store.usage()?;
        assert_eq!(prepare(&actor)?.relationships.contains(&runs_on), expected);
        assert_eq!(store.usage()?, before);
    }
    let mut hidden = actor.clone();
    hidden.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    assert!(!prepare(&hidden)?.relationships.contains(&runs_on));
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(guest.clone()),
                to: Some(host.clone()),
                kind: runs_on,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    let Reply::Detail(shown) = call(
        &store,
        &actor,
        Command::Read(api::Read {
            target: Some(guest.clone()),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail")
    };
    let relation = shown.relations[0].clone();
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(host.clone()),
            expected: Some(3),
            kind: K::SoftwareInstallation as i32,
            changes: vec![wire::Field {
                name: "virtualization_role".into(),
                value: Some(wire::field::Value::Clear(wire::NullValue::NullValue as i32)),
            }],
            ..Default::default()
        }),
    )?;
    assert!(!prepare(&actor)?.relationships.contains(&runs_on));
    call(
        &store,
        &hidden,
        Command::Relation(api::Relationship {
            relation: Some(relation),
            remove: true,
        }),
    )?;
    let Reply::Detail(shown) = call(
        &store,
        &actor,
        Command::Read(api::Read {
            target: Some(guest),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail")
    };
    assert!(shown.relations.is_empty());
    Ok(())
}

// Oppositely stored containment and execution edges must not close an ownership cycle in either order.
#[test]
fn hypervisor_ownership_cycles_are_rejected_in_both_insertion_orders() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    for containment_first in [true, false] {
        let guest = create(&store, &actor, K::VirtualMachine, "Guest")?;
        let host = changed(call(
            &store,
            &actor,
            Command::Write(api::Write {
                kind: K::SoftwareInstallation as i32,
                changes: vec![
                    text_field("name", "Host OS"),
                    text_field("virtualization_role", "VIRTUALIZATION_ROLE_HYPERVISOR"),
                ],
                ..Default::default()
            }),
        )?);
        let contains = api::Relationship {
            relation: Some(wire::Relation {
                from: Some(guest.clone()),
                to: Some(host.clone()),
                kind: wire::RelationKind::Contains as i32,
                ..Default::default()
            }),
            remove: false,
        };
        let runs = api::Relationship {
            relation: Some(wire::Relation {
                from: Some(guest.clone()),
                to: Some(host.clone()),
                kind: wire::RelationKind::RunsOn as i32,
                ..Default::default()
            }),
            remove: false,
        };
        let (first, closing) = if containment_first {
            (contains, runs)
        } else {
            (runs, contains)
        };
        call(&store, &actor, Command::Relation(first))?;
        let before = store.usage()?;
        assert!(matches!(
            call(&store, &actor, Command::Relation(closing.clone())),
            Err(Error::Invalid)
        ));
        assert_eq!(store.usage()?, before);
        // Trusted host writes share cycle enforcement with workspace writes.
        let mut relation = closing.relation.ok_or("relation")?;
        relation.relation_id = omloom_contracts::ids::RelationId::generate().to_string();
        relation.authority_id = omloom_contracts::ids::AuthorityId::generate().to_string();
        relation.revision = 1;
        assert!(matches!(
            store.save_relation(
                &admit(wire::record::Body::Relation(relation)),
                None,
                "provider",
                100
            ),
            Err(Error::Invalid)
        ));
        assert_eq!(store.usage()?, before);
    }
    Ok(())
}

// A move between installations on the same hardware remains valid; a later
// placement replacement cannot close a multi-installation cycle.
#[test]
fn shared_hypervisor_ancestry_survives_moves_but_indirect_cycles_do_not() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let device = create(&store, &actor, K::Device, "Hardware")?;
    let mut hosts = Vec::new();
    for name in ["First OS", "Second OS"] {
        hosts.push(changed(within(
            &store,
            &actor,
            focused(&store, &device)?,
            Command::Write(api::Write {
                kind: K::SoftwareInstallation as i32,
                parent: Some(device.clone()),
                changes: vec![
                    text_field("name", name),
                    text_field("virtualization_role", "VIRTUALIZATION_ROLE_HYPERVISOR"),
                ],
                ..Default::default()
            }),
        )?));
    }
    let guest = create(&store, &actor, K::VirtualMachine, "Shared guest")?;
    let mut placement = wire::Relation {
        from: Some(guest.clone()),
        kind: wire::RelationKind::RunsOn as i32,
        ..Default::default()
    };
    for host in &hosts {
        placement.to = Some(host.clone());
        call(
            &store,
            &actor,
            Command::Relation(api::Relationship {
                relation: Some(placement.clone()),
                remove: false,
            }),
        )?;
        let Reply::Detail(current) = call(
            &store,
            &actor,
            Command::Read(api::Read {
                target: Some(guest.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err("detail".into());
        };
        placement = current
            .relations
            .into_iter()
            .find(|r| r.kind == wire::RelationKind::RunsOn as i32)
            .ok_or("placement")?;
    }
    let vm = create(&store, &actor, K::VirtualMachine, "Nested guest")?;
    let nested = changed(within(
        &store,
        &actor,
        focused(&store, &guest)?,
        Command::Write(api::Write {
            kind: K::SoftwareInstallation as i32,
            parent: Some(guest.clone()),
            changes: vec![
                text_field("name", "Nested OS"),
                text_field("virtualization_role", "VIRTUALIZATION_ROLE_HYPERVISOR"),
            ],
            ..Default::default()
        }),
    )?);
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(vm.clone()),
                to: Some(nested),
                kind: wire::RelationKind::RunsOn as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    let inner = changed(within(
        &store,
        &actor,
        focused(&store, &vm)?,
        Command::Write(api::Write {
            kind: K::SoftwareInstallation as i32,
            parent: Some(vm),
            changes: vec![
                text_field("name", "Inner OS"),
                text_field("virtualization_role", "VIRTUALIZATION_ROLE_HYPERVISOR"),
            ],
            ..Default::default()
        }),
    )?);
    let before = store.usage()?;
    placement.to = Some(inner);
    // Guest -> nested OS -> nested guest -> inner OS -> guest would close the cycle.
    assert!(matches!(
        call(
            &store,
            &actor,
            Command::Relation(api::Relationship {
                relation: Some(placement),
                remove: false
            })
        ),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A bad address must roll back the whole creation, including placement and earlier facts.
#[test]
fn initial_addresses_are_atomic_and_do_not_invent_interfaces_or_vlans() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let request = api::Create {
        kind: K::SoftwareInstallation as i32,
        changes: vec![text_field("name", "Hypervisor")],
        addresses: vec![
            api::InitialAddress {
                address: "192.0.2.10".into(),
                prefix_length: None,
                vlan_tag: Some(42),
                interface_name: None,
            },
            api::InitialAddress {
                address: "2001:db8::10".into(),
                prefix_length: Some(64),
                vlan_tag: None,
                interface_name: None,
            },
        ],
        ..Default::default()
    };
    let mut bad = request.clone();
    bad.addresses[1].address = "not an address".into();
    let before = store.usage()?;
    assert_eq!(
        refused_field(call(&store, &actor, Command::Create(bad))),
        (
            "create.addresses[1].address".into(),
            FieldReason::InvalidAddress
        )
    );
    assert_eq!(store.usage()?, before);
    let mut bad_prefix = request.clone();
    bad_prefix.addresses[1].prefix_length = Some(129);
    assert_eq!(
        refused_field(call(&store, &actor, Command::Create(bad_prefix))),
        (
            "create.addresses[1].prefix_length".into(),
            FieldReason::OutOfRange {
                least: 0,
                most: 128
            }
        )
    );
    assert_eq!(
        store.usage()?,
        before,
        "late validation must roll back earlier staged facts"
    );
    let target = changed(call(&store, &actor, Command::Create(request))?);
    let shown = detail(&store, &actor, &target)?;
    assert_eq!(shown.relations.len(), 2);
    assert!(
        shown
            .related
            .iter()
            .all(|i| i.kind == K::AddressReference as i32)
    );
    let v4 = shown
        .related
        .iter()
        .find(|i| i.fields.contains(&text_field("name", "192.0.2.10")))
        .ok_or("v4")?;
    let fields = detail(&store, &actor, v4.target.as_ref().ok_or("target")?)?
        .item
        .ok_or("item")?
        .fields;
    assert!(
        fields
            .iter()
            .any(|f| f.name == "vlan_tag" && f.value == Some(wire::field::Value::Integer(42)))
    );
    assert!(!fields.iter().any(|f| f.name == "prefix_length"));
    Ok(())
}

// A hypervisor is an installation even when hardware is unknown; VM attachment is atomic.
#[test]
fn hypervisor_installation_owns_vms_without_inventing_hardware() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = changed(call(
        &store,
        &actor,
        Command::Write(api::Write {
            kind: K::SoftwareInstallation as i32,
            changes: vec![
                text_field("name", "Proxmox"),
                text_field("virtualization_role", "VIRTUALIZATION_ROLE_HYPERVISOR"),
            ],
            ..Default::default()
        }),
    )?);
    let guest = changed(within(
        &store,
        &actor,
        focused(&store, &host)?,
        Command::Write(api::Write {
            kind: K::VirtualMachine as i32,
            parent: Some(host.clone()),
            changes: vec![text_field("name", "Guest")],
            ..Default::default()
        }),
    )?);
    let shown = detail(&store, &actor, &host)?;
    assert!(
        shown
            .relations
            .iter()
            .any(|r| r.from.as_ref() == Some(&guest)
                && r.to.as_ref() == Some(&host)
                && r.kind == wire::RelationKind::RunsOn as i32)
    );
    let Reply::Page(page) = call(
        &store,
        &actor,
        Command::Query(api::Query {
            view: api::View::Virtualization as i32,
            ..query()
        }),
    )?
    else {
        panic!("page")
    };
    assert_eq!(page.total, 2);
    assert!(page.items.iter().all(|i| i.kind != K::Device as i32));
    let os = create(&store, &actor, K::SoftwareInstallation, "ordinary OS")?;
    let before = store.usage()?;
    let denied = within(
        &store,
        &actor,
        focused(&store, &os)?,
        Command::Write(api::Write {
            kind: K::VirtualMachine as i32,
            parent: Some(os),
            changes: vec![text_field("name", "invalid guest")],
            ..Default::default()
        }),
    );
    assert!(matches!(denied, Err(Error::Invalid)));
    assert_eq!(store.usage()?, before);
    let mut limited = actor.clone();
    limited.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    let denied = within(
        &store,
        &limited,
        focused(&store, &host)?,
        Command::Write(api::Write {
            kind: K::VirtualMachine as i32,
            parent: Some(host.clone()),
            changes: vec![text_field("name", "hidden role")],
            ..Default::default()
        }),
    );
    assert!(matches!(denied, Err(Error::Denied)));
    assert_eq!(store.usage()?, before);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert!(
        detail(&store, &actor, &host)?
            .relations
            .iter()
            .any(|r| r.from.as_ref() == Some(&guest))
    );
    Ok(())
}

// Hardware labels group the virtualization roots; their VMs remain one level below.
#[test]
fn virtualization_root_keeps_hosted_hypervisors_without_flattening_guests() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let server = create(&store, &actor, K::Device, "server")?;
    let host = changed(within(
        &store,
        &actor,
        focused(&store, &server)?,
        Command::Write(api::Write {
            kind: K::SoftwareInstallation as i32,
            parent: Some(server),
            changes: vec![
                text_field("name", "Hypervisor"),
                text_field("virtualization_role", "VIRTUALIZATION_ROLE_HYPERVISOR"),
            ],
            ..Default::default()
        }),
    )?);
    let guest = changed(within(
        &store,
        &actor,
        focused(&store, &host)?,
        Command::Write(api::Write {
            kind: K::VirtualMachine as i32,
            parent: Some(host.clone()),
            changes: vec![text_field("name", "guest")],
            ..Default::default()
        }),
    )?);
    let Reply::Page(page) = call(
        &store,
        &actor,
        Command::Query(api::Query {
            view: api::View::Virtualization as i32,
            level_only: true,
            ..query()
        }),
    )?
    else {
        panic!("page")
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&host));
    // The filter suggestions must follow the same grouping as the table.
    let present = |kind: K| {
        let query = api::Query {
            view: api::View::Virtualization as i32,
            level_only: true,
            kinds: vec![kind as i32],
            ..query()
        };
        match call(&store, &actor, Command::QueryPresence(query))? {
            Reply::QueryPresence(result) => Ok(result.present),
            _ => Err(Error::Corrupt),
        }
    };
    assert!(present(K::SoftwareInstallation)?);
    assert!(!present(K::VirtualMachine)?);
    // Disabling the role preserves the VM's placement fact and inventory visibility.
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(host),
            expected: Some(1),
            kind: K::SoftwareInstallation as i32,
            changes: vec![text_field(
                "virtualization_role",
                "VIRTUALIZATION_ROLE_NOT_HYPERVISOR",
            )],
            ..Default::default()
        }),
    )?;
    let Reply::Page(page) = call(
        &store,
        &actor,
        Command::Query(api::Query {
            view: api::View::Virtualization as i32,
            level_only: true,
            ..query()
        }),
    )?
    else {
        panic!("page")
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&guest));
    assert!(!present(K::SoftwareInstallation)?);
    assert!(present(K::VirtualMachine)?);
    let Reply::Detail(guest_detail) = call(
        &store,
        &actor,
        Command::Read(api::Read {
            target: Some(guest),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail")
    };
    let relation = guest_detail
        .relations
        .into_iter()
        .find(|r| r.kind == wire::RelationKind::RunsOn as i32)
        .ok_or("placement")?;
    // Removing an old placement is authorized independently of the host's current capability.
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(relation),
            remove: true,
        }),
    )?;
    Ok(())
}

// A hidden host role cannot hide a permitted guest or leak its value through root membership.
#[test]
fn virtualization_root_keeps_guests_when_host_role_is_unreadable() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = changed(call(
        &store,
        &actor,
        Command::Write(api::Write {
            kind: K::SoftwareInstallation as i32,
            changes: vec![
                text_field("name", "restricted host"),
                text_field(
                    "virtualization_role",
                    api::VirtualizationRole::Hypervisor.as_str_name(),
                ),
            ],
            ..Default::default()
        }),
    )?);
    let guest = changed(within(
        &store,
        &actor,
        focused(&store, &host)?,
        Command::Write(api::Write {
            kind: K::VirtualMachine as i32,
            parent: Some(host.clone()),
            changes: vec![text_field("name", "permitted guest")],
            ..Default::default()
        }),
    )?);
    let visible_host = changed(call(
        &store,
        &actor,
        Command::Write(api::Write {
            kind: K::SoftwareInstallation as i32,
            changes: vec![
                text_field("name", "visible host"),
                text_field(
                    "virtualization_role",
                    api::VirtualizationRole::Hypervisor.as_str_name(),
                ),
            ],
            ..Default::default()
        }),
    )?);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let mut reader = actor.clone();
    reader.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    reader.grants.push(Grant {
        scope: Scope::Targets(vec![AssetRef::try_from(&visible_host)?]),
        read: Fields::Selected(vec!["virtualization_role".into()]),
        write: Fields::Selected(vec![]),
        writable: false,
    });
    for role in [
        Some(api::VirtualizationRole::Hypervisor),
        Some(api::VirtualizationRole::NotHypervisor),
        None,
    ] {
        let expected = detail(&store, &actor, &host)?.item.ok_or("host")?.revision;
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(host.clone()),
                expected: Some(expected),
                kind: K::SoftwareInstallation as i32,
                changes: vec![wire::Field {
                    name: "virtualization_role".into(),
                    value: Some(match role {
                        Some(role) => wire::field::Value::Text(role.as_str_name().into()),
                        None => wire::field::Value::Clear(wire::NullValue::NullValue as i32),
                    }),
                }],
                ..Default::default()
            }),
        )?;
        let before = store.usage()?;
        for kinds in [vec![], vec![K::VirtualMachine as i32]] {
            let vm_only = !kinds.is_empty();
            let Reply::Page(page) = call(
                &store,
                &reader,
                Command::Query(api::Query {
                    view: api::View::Virtualization as i32,
                    level_only: true,
                    kinds,
                    ..query()
                }),
            )?
            else {
                panic!("page")
            };
            assert_eq!(page.total, if vm_only { 1 } else { 2 });
            let targets: Vec<_> = page
                .items
                .iter()
                .filter_map(|i| i.target.as_ref())
                .collect();
            assert!(targets.contains(&&guest));
            assert!(!targets.contains(&&host));
            assert_eq!(targets.contains(&&visible_host), !vm_only);
            assert_eq!(page.items.len() as u64, page.total);
        }
        assert_eq!(
            store.usage()?,
            before,
            "permission-filtered reads cannot write"
        );
        assert!(
            !detail(&store, &reader, &host)?
                .item
                .ok_or("host")?
                .fields
                .iter()
                .any(|f| f.name == "virtualization_role")
        );
    }
    Ok(())
}

// Existing direct device placements must not hide a guest behind a filtered hardware parent.
#[test]
fn virtualization_root_keeps_device_hosted_vms_visible() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let device = create(&store, &actor, K::Device, "existing server")?;
    let guest = create(&store, &actor, K::VirtualMachine, "existing guest")?;
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(guest.clone()),
                to: Some(device),
                kind: wire::RelationKind::RunsOn as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    for kinds in [vec![], vec![K::VirtualMachine as i32]] {
        let Reply::Page(page) = call(
            &store,
            &actor,
            Command::Query(api::Query {
                view: api::View::Virtualization as i32,
                level_only: true,
                kinds,
                ..query()
            }),
        )?
        else {
            panic!("page")
        };
        assert_eq!(page.total, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].target.as_ref(), Some(&guest));
    }
    assert_eq!(store.usage()?, before, "browsing cannot rewrite placements");
    Ok(())
}

// OS names cannot assert enabled virtualization; an explicit negative differs from unknown.
#[test]
fn windows_and_linux_become_hypervisors_only_when_the_role_is_enabled() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    for name in ["Windows Server", "Linux"] {
        let os = create(&store, &actor, K::SoftwareInstallation, name)?;
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(os.clone()),
                expected: Some(1),
                kind: K::SoftwareInstallation as i32,
                changes: vec![text_field(
                    "virtualization_role",
                    "VIRTUALIZATION_ROLE_NOT_HYPERVISOR",
                )],
                ..Default::default()
            }),
        )?;
        let Reply::Page(before) = call(
            &store,
            &actor,
            Command::Query(api::Query {
                view: api::View::Virtualization as i32,
                ..query()
            }),
        )?
        else {
            panic!("page")
        };
        assert_eq!(before.total, 0);
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(os.clone()),
                expected: Some(2),
                kind: K::SoftwareInstallation as i32,
                changes: vec![text_field(
                    "virtualization_role",
                    "VIRTUALIZATION_ROLE_HYPERVISOR",
                )],
                ..Default::default()
            }),
        )?;
        let Reply::Page(after) = call(
            &store,
            &actor,
            Command::Query(api::Query {
                view: api::View::Virtualization as i32,
                ..query()
            }),
        )?
        else {
            panic!("page")
        };
        assert_eq!(after.total, 1);
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(os),
                expected: Some(3),
                kind: K::SoftwareInstallation as i32,
                changes: vec![text_field(
                    "virtualization_role",
                    "VIRTUALIZATION_ROLE_NOT_HYPERVISOR",
                )],
                ..Default::default()
            }),
        )?;
    }
    Ok(())
}

// Absent optional settings cannot be erased by replacement and need no read grant.
#[test]
fn network_replacement_allows_absent_unreadable_settings() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let mut limited = actor.clone();
    limited.grants[0].read = Fields::Selected(
        ["name", "cidr", "address_space", "sharing"]
            .map(str::to_owned)
            .into(),
    );
    for (kind, cidr) in [
        (K::IpAddress, "192.0.2.10/32"),
        (K::Prefix, "198.51.100.0/24"),
    ] {
        let request = api::Network {
            kind: kind as i32,
            name: "allocation".into(),
            cidr: cidr.into(),
            address_space: Some(space.clone()),
            sharing: api::SharedUse::Exclusive as i32,
            ..Default::default()
        };
        let target = changed(call(&store, &actor, Command::Network(request.clone()))?);
        call(
            &store,
            &limited,
            Command::Network(api::Network {
                target: Some(target.clone()),
                expected: Some(store.asset(AssetRef::try_from(&target)?)?.revision),
                name: "renamed".into(),
                ..request
            }),
        )?;
        assert!(
            detail(&store, &actor, &target)?
                .item
                .ok_or("item")?
                .fields
                .iter()
                .any(|f| f.name == "name"
                    && f.value == Some(wire::field::Value::Text("renamed".into())))
        );
    }
    Ok(())
}

// A replacement cannot erase settings omitted by the actor's field projection.
#[test]
fn network_replacement_requires_readable_current_settings() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let routing = create(&store, &actor, K::Vrf, "routing")?;
    let link = create(&store, &actor, K::L2Domain, "link")?;
    let request = api::Network {
        kind: K::IpAddress as i32,
        name: "allocation".into(),
        cidr: "192.0.2.10/32".into(),
        address_space: Some(space),
        link: Some(link),
        routing: Some(routing),
        sharing: api::SharedUse::Exclusive as i32,
        ..Default::default()
    };
    let target = changed(call(&store, &actor, Command::Network(request.clone()))?);
    let original = detail(&store, &actor, &target)?.item;
    for hidden in ["routing_context", "link_scope"] {
        let mut limited = actor.clone();
        limited.grants[0].read = Fields::Selected(
            [
                "name",
                "cidr",
                "address_space",
                "sharing",
                "link_scope",
                "routing_context",
                "vrid",
            ]
            .into_iter()
            .filter(|name| *name != hidden)
            .map(str::to_owned)
            .collect(),
        );
        // Positive control: restoring only this field must admit the same replacement.
        let mut readable = limited.clone();
        if let Fields::Selected(fields) = &mut readable.grants[0].read {
            fields.push(hidden.into());
        }
        call(
            &store,
            &readable,
            Command::Network(api::Network {
                target: Some(target.clone()),
                expected: Some(store.asset(AssetRef::try_from(&target)?)?.revision),
                ..request.clone()
            }),
        )?;
        let shown = detail(&store, &limited, &target)?;
        assert!(
            shown
                .item
                .as_ref()
                .ok_or("item")?
                .fields
                .iter()
                .all(|f| f.name != hidden)
        );
        let before = store.usage()?;
        let result = call(
            &store,
            &limited,
            Command::Network(api::Network {
                target: Some(target.clone()),
                expected: Some(store.asset(AssetRef::try_from(&target)?)?.revision),
                name: "renamed".into(),
                link: if hidden == "link_scope" {
                    None
                } else {
                    request.link.clone()
                },
                routing: if hidden == "routing_context" {
                    None
                } else {
                    request.routing.clone()
                },
                ..request.clone()
            }),
        );
        assert!(
            matches!(result, Err(Error::Denied)),
            "hidden {hidden}: {result:?}"
        );
        assert_eq!(store.usage()?, before);
        assert_eq!(detail(&store, &actor, &target)?.item, original);
    }
    Ok(())
}

// Interface assignment needs a canonical allocation; missing binding is user input, not corruption.
#[test]
fn unbound_configured_address_assignment_is_invalid_and_atomic() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let interface = create(&store, &actor, K::Interface, "eth0")?;
    let request = api::Address {
        parent: Some(interface.clone()),
        address: Some("192.0.2.10".into()),
        meaning: Some(api::AddressMeaning::Configured as i32),
        ..Default::default()
    };
    let before = store.usage()?;
    let result = within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(before.revision),
            ..Default::default()
        },
        Command::Address(api::Address {
            interface: Some(Box::new(interface.clone())),
            ..request.clone()
        }),
    );
    assert!(
        matches!(result, Err(Error::Invalid)),
        "unexpected creation result: {result:?}"
    );
    assert_eq!(store.usage()?, before);
    let fact = changed(within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(before.revision),
            ..Default::default()
        },
        Command::Address(request),
    )?);
    let before = store.usage()?;
    let result = within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(before.revision),
            ..Default::default()
        },
        Command::Address(api::Address {
            expected: Some(store.asset(AssetRef::try_from(&fact)?)?.revision),
            target: Some(fact),
            interface: Some(Box::new(interface)),
            ..Default::default()
        }),
    );
    assert!(
        matches!(result, Err(Error::Invalid)),
        "unexpected update result: {result:?}"
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

fn configured_owner_attachment(create_bound: bool) -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "space")?;
    let owner = create(&store, &actor, K::Interface, "proposed owner")?;
    let assigned = create(&store, &actor, K::Interface, "assigned owner")?;
    let canonical = changed(call(
        &store,
        &actor,
        Command::Network(api::Network {
            kind: K::IpAddress as i32,
            name: "allocation".into(),
            sharing: api::SharedUse::Exclusive as i32,
            cidr: "192.0.2.10/32".into(),
            address_space: Some(space),
            ..Default::default()
        }),
    )?);
    call(
        &store,
        &actor,
        Command::Member(api::Member {
            address: Some(canonical.clone()),
            interface: Some(assigned.clone()),
            expected: store.asset(AssetRef::try_from(&canonical)?)?.revision,
            ..Default::default()
        }),
    )?;
    let address = api::Address {
        address: Some("192.0.2.10".into()),
        meaning: Some(api::AddressMeaning::Configured as i32),
        binding: Some(canonical.clone()),
        ..Default::default()
    };
    let fact = if create_bound {
        None
    } else {
        Some(changed(within(
            &store,
            &actor,
            api::WorkingContext {
                expected: Some(store.usage()?.revision),
                ..Default::default()
            },
            Command::Address(address.clone()),
        )?))
    };
    let command = if let Some(fact) = &fact {
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(owner.clone()),
                to: Some(fact.clone()),
                kind: wire::RelationKind::Contains as i32,
                ..Default::default()
            }),
            remove: false,
        })
    } else {
        Command::Address(api::Address {
            parent: Some(owner.clone()),
            ..address.clone()
        })
    };
    let before = store.usage()?;
    let result = within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(before.revision),
            ..Default::default()
        },
        command,
    );
    assert!(
        matches!(result, Err(Error::Conflict)),
        "conflicting owner accepted: {result:?}"
    );
    assert_eq!(
        store.usage()?,
        before,
        "rejected attachment must leave no asset, edge or audit"
    );
    if let Some(fact) = &fact {
        assert!(store.relations(AssetRef::try_from(fact)?, 128)?.is_empty());
    }
    // The same transaction accepts the actual assigned interface, without changing the allocation.
    let command = if let Some(fact) = fact {
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(assigned.clone()),
                to: Some(fact),
                kind: wire::RelationKind::Contains as i32,
                ..Default::default()
            }),
            remove: false,
        })
    } else {
        Command::Address(api::Address {
            parent: Some(assigned.clone()),
            ..address
        })
    };
    within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(before.revision),
            ..Default::default()
        },
        command,
    )?;
    assert_eq!(
        detail(&store, &actor, &canonical)?.participants[0]
            .interface
            .as_ref(),
        Some(&assigned)
    );
    Ok(())
}

// An existing configured reference cannot acquire a parent that contradicts its bound allocation.
#[test]
fn configured_reference_rechecks_binding_when_adding_interface_owner() -> TestResult {
    configured_owner_attachment(false)
}

// Creation must check the proposed parent after the reference exists inside the same transaction.
#[test]
fn configured_reference_rechecks_binding_when_created_with_interface_owner() -> TestResult {
    configured_owner_attachment(true)
}

// Assignment order must not bypass configured-reference ownership, including atomic reconciliation.
#[test]
fn exclusive_participant_rechecks_existing_configured_references() -> TestResult {
    for atomic in [false, true] {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        let actor = operator();
        let space = create(&store, &actor, K::AddressSpace, "space")?;
        let owner = create(&store, &actor, K::Interface, "configured owner")?;
        let other = create(&store, &actor, K::Interface, "other interface")?;
        let canonical = changed(call(
            &store,
            &actor,
            Command::Network(api::Network {
                kind: K::IpAddress as i32,
                name: "allocation".into(),
                sharing: api::SharedUse::Exclusive as i32,
                cidr: "192.0.2.10/32".into(),
                address_space: Some(space),
                ..Default::default()
            }),
        )?);
        let fact = changed(within(
            &store,
            &actor,
            focused(&store, &owner)?,
            Command::Address(api::Address {
                address: Some("192.0.2.10".into()),
                meaning: Some(api::AddressMeaning::Configured as i32),
                parent: Some(owner.clone()),
                ..Default::default()
            }),
        )?);
        if !atomic {
            within(
                &store,
                &actor,
                api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                },
                Command::Address(api::Address {
                    target: Some(fact.clone()),
                    expected: Some(1),
                    binding: Some(canonical.clone()),
                    ..Default::default()
                }),
            )?;
        }
        let before = store.usage()?;
        let command = if atomic {
            Command::Address(api::Address {
                target: Some(fact.clone()),
                expected: Some(1),
                binding: Some(canonical.clone()),
                interface: Some(Box::new(other)),
                ..Default::default()
            })
        } else {
            Command::Member(api::Member {
                address: Some(canonical.clone()),
                interface: Some(other),
                expected: store.asset(AssetRef::try_from(&canonical)?)?.revision,
                ..Default::default()
            })
        };
        let result = within(
            &store,
            &actor,
            api::WorkingContext {
                expected: Some(before.revision),
                ..Default::default()
            },
            command,
        );
        assert!(
            matches!(result, Err(Error::Conflict)),
            "conflicting assignment accepted (atomic={atomic}): {result:?}"
        );
        assert_eq!(
            store.usage()?,
            before,
            "conflicting assignment must roll back the whole command"
        );
        assert!(detail(&store, &actor, &canonical)?.participants.is_empty());
        if atomic {
            assert!(
                detail(&store, &actor, &fact)?
                    .item
                    .expect("fact")
                    .fields
                    .iter()
                    .all(|f| f.name != "binding")
            );
        }
        // The configured owner can still accept its own allocation.
        within(
            &store,
            &actor,
            api::WorkingContext {
                expected: Some(before.revision),
                ..Default::default()
            },
            Command::Address(api::Address {
                target: Some(fact),
                expected: Some(if atomic { 1 } else { 2 }),
                binding: Some(canonical.clone()),
                interface: Some(Box::new(owner.clone())),
                ..Default::default()
            }),
        )?;
        assert_eq!(
            detail(&store, &actor, &canonical)?.participants[0]
                .interface
                .as_ref(),
            Some(&owner)
        );
    }
    Ok(())
}

// Retaining a mapping cannot bypass exclusive-interface checks when destination knowledge becomes configuration.
#[test]
fn retained_binding_rechecks_configured_owner_without_explicit_rebinding() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let owner = create(&store, &actor, K::Interface, "reference owner")?;
    let participant = create(&store, &actor, K::Interface, "allocation participant")?;
    let canonical = changed(call(
        &store,
        &actor,
        Command::Network(api::Network {
            kind: K::IpAddress as i32,
            name: "canonical".into(),
            cidr: "192.0.2.10/32".into(),
            sharing: api::SharedUse::Exclusive as i32,
            address_space: Some(space),
            ..Default::default()
        }),
    )?);
    call(
        &store,
        &actor,
        Command::Member(api::Member {
            address: Some(canonical.clone()),
            interface: Some(participant),
            expected: store.asset(AssetRef::try_from(&canonical)?)?.revision,
            ..Default::default()
        }),
    )?;
    let fact = changed(within(
        &store,
        &actor,
        focused(&store, &owner)?,
        Command::Address(api::Address {
            address: Some("192.0.2.10".into()),
            meaning: Some(api::AddressMeaning::Destination as i32),
            parent: Some(owner),
            ..Default::default()
        }),
    )?);
    within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(store.usage()?.revision),
            ..Default::default()
        },
        Command::Address(api::Address {
            target: Some(fact.clone()),
            expected: Some(1),
            binding: Some(canonical.clone()),
            ..Default::default()
        }),
    )?;
    for binding in [Some(canonical), None] {
        let before = store.usage()?;
        assert!(
            matches!(
                within(
                    &store,
                    &actor,
                    api::WorkingContext {
                        expected: Some(before.revision),
                        ..Default::default()
                    },
                    Command::Address(api::Address {
                        target: Some(fact.clone()),
                        expected: Some(2),
                        meaning: Some(api::AddressMeaning::Configured as i32),
                        binding,
                        ..Default::default()
                    })
                ),
                Err(Error::Conflict)
            ),
            "retained and explicit mappings must enforce the same ownership invariant"
        );
        assert_eq!(store.usage()?, before);
    }
    // An unrelated local description still needs no access to the canonical allocation.
    let mut local = actor.clone();
    local.grants = vec![Grant {
        scope: Scope::Targets(vec![AssetRef::try_from(&fact)?]),
        read: Fields::All,
        write: Fields::Selected(vec!["description".into()]),
        writable: true,
    }];
    let mut edit = api::Address {
        target: Some(fact.clone()),
        expected: Some(2),
        changes: vec![text_field("description", "local note")],
        ..Default::default()
    };
    within(
        &store,
        &local,
        focused(&store, &fact)?,
        Command::Address(edit.clone()),
    )?;
    edit.expected = Some(3);
    let before = store.usage()?;
    within(
        &store,
        &local,
        focused(&store, &fact)?,
        Command::Address(edit),
    )?;
    assert_eq!(
        store.usage()?,
        before,
        "identical local edits must not write"
    );
    assert!(
        detail(&store, &actor, &fact)?
            .item
            .expect("fact")
            .fields
            .contains(&text_field(
                "meaning",
                api::AddressMeaning::Destination.as_str_name()
            ))
    );
    Ok(())
}

// Clearing the required IPv6 zone must fail identically for explicit and retained reconciliation.
#[test]
fn retained_link_local_binding_requires_zone_after_details_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let link = create(&store, &actor, K::L2Domain, "link")?;
    let canonical = changed(call(
        &store,
        &actor,
        Command::Network(api::Network {
            kind: K::IpAddress as i32,
            name: "canonical".into(),
            cidr: "fe80::1/128".into(),
            address_space: Some(space),
            sharing: api::SharedUse::Exclusive as i32,
            link: Some(link),
            ..Default::default()
        }),
    )?);
    let fact = changed(within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(store.usage()?.revision),
            ..Default::default()
        },
        Command::Address(api::Address {
            address: Some("fe80::1".into()),
            zone: Some("en0".into()),
            binding: Some(canonical.clone()),
            ..Default::default()
        }),
    )?);
    for binding in [Some(canonical.clone()), None] {
        let before = store.usage()?;
        assert!(
            matches!(
                within(
                    &store,
                    &actor,
                    api::WorkingContext {
                        expected: Some(before.revision),
                        ..Default::default()
                    },
                    Command::Address(api::Address {
                        target: Some(fact.clone()),
                        expected: Some(1),
                        clear_zone: true,
                        binding,
                        ..Default::default()
                    })
                ),
                Err(Error::Incomplete)
            ),
            "a reconciled link-local reference cannot lose its zone"
        );
        assert_eq!(store.usage()?, before);
    }
    within(
        &store,
        &actor,
        focused(&store, &fact)?,
        Command::Address(api::Address {
            target: Some(fact.clone()),
            expected: Some(1),
            zone: Some("en1".into()),
            ..Default::default()
        }),
    )?;
    let fields = detail(&store, &actor, &fact)?.item.expect("fact").fields;
    assert!(fields.contains(&text_field("zone", "en1")));
    assert!(fields.contains(&text_field(
        "binding",
        &format!("{}/{}", canonical.asset_id, canonical.incarnation)
    )));
    Ok(())
}

// Dedicated address semantics cannot be bypassed through ordinary description/company changes.
#[test]
fn direct_address_changes_reject_reserved_network_fields() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let fact = changed(call(
        &store,
        &actor,
        Command::Address(api::Address {
            address: Some("192.0.2.10".into()),
            ..Default::default()
        }),
    )?);
    for value in [
        wire::Field {
            name: "prefix_length".into(),
            value: Some(wire::field::Value::Integer(64)),
        },
        text_field("address", "192.0.2.11"),
        text_field("meaning", api::AddressMeaning::Configured.as_str_name()),
        text_field("zone", "en0"),
        text_field(
            "binding",
            &format!("{}/{}", fact.asset_id, fact.incarnation),
        ),
    ] {
        for target in [None, Some(fact.clone())] {
            let before = store.usage()?;
            let request = api::Address {
                expected: target.as_ref().map(|_| 1),
                address: target.is_none().then(|| "192.0.2.20".into()),
                target,
                changes: vec![value.clone()],
                ..Default::default()
            };
            assert!(
                matches!(
                    call(&store, &actor, Command::Address(request)),
                    Err(Error::Invalid)
                ),
                "reserved field {}",
                value.name
            );
            assert_eq!(store.usage()?, before);
        }
    }
    call(
        &store,
        &actor,
        Command::Address(api::Address {
            target: Some(fact.clone()),
            expected: Some(1),
            changes: vec![text_field("description", "reviewed fact")],
            ..Default::default()
        }),
    )?;
    let fields = detail(&store, &actor, &fact)?.item.expect("fact").fields;
    assert!(fields.contains(&text_field("address", "192.0.2.10")));
    assert!(fields.contains(&text_field("description", "reviewed fact")));
    assert!(
        fields
            .iter()
            .all(|f| !["prefix_length", "zone", "binding"].contains(&f.name.as_str()))
    );
    Ok(())
}

// Automatic unicast selection skips subnet anycast while retaining point-to-point and host routes.
#[test]
fn next_available_skips_ipv6_subnet_router_anycast() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "allocation namespace")?;
    for (cidr, addresses) in [
        ("2001:db8:1::/64", vec!["2001:db8:1::1"]),
        (
            "2001:db8:2::/126",
            vec!["2001:db8:2::1", "2001:db8:2::2", "2001:db8:2::3"],
        ),
        ("2001:db8:3::/127", vec!["2001:db8:3::", "2001:db8:3::1"]),
        ("2001:db8:4::9/128", vec!["2001:db8:4::9"]),
        ("192.0.2.0/30", vec!["192.0.2.1", "192.0.2.2"]),
        ("198.51.100.0/31", vec!["198.51.100.0", "198.51.100.1"]),
        ("203.0.113.9/32", vec!["203.0.113.9"]),
    ] {
        let prefix = changed(call(
            &store,
            &actor,
            Command::Network(api::Network {
                kind: K::Prefix as i32,
                name: cidr.into(),
                sharing: api::SharedUse::Exclusive as i32,
                cidr: cidr.into(),
                address_space: Some(space.clone()),
                ..Default::default()
            }),
        )?);
        let request = api::Network {
            kind: K::IpAddress as i32,
            name: "automatic allocation".into(),
            sharing: api::SharedUse::Exclusive as i32,
            parent: Some(Box::new(prefix.clone())),
            cidr: cidr.into(),
            next_available: true,
            ..Default::default()
        };
        for address in addresses {
            let allocated = changed(within(
                &store,
                &actor,
                focused(&store, &prefix)?,
                Command::Network(request.clone()),
            )?);
            let item = detail(&store, &actor, &allocated)?
                .item
                .ok_or("allocation")?;
            let Some(wire::field::Value::Text(actual)) = item
                .fields
                .iter()
                .find(|field| field.name == "cidr")
                .and_then(|field| field.value.as_ref())
            else {
                panic!("cidr");
            };
            assert_eq!(actual.split('/').next(), Some(address));
        }
        if !cidr.ends_with("/64") {
            let before = store.usage()?;
            assert!(matches!(
                within(
                    &store,
                    &actor,
                    focused(&store, &prefix)?,
                    Command::Network(request)
                ),
                Err(Error::Limit)
            ));
            assert_eq!(store.usage()?, before);
        }
    }
    Ok(())
}

// Next-available cannot search a range wider than the selected parent, for either IP family.
#[test]
fn next_available_rejects_ranges_outside_the_parent_prefix() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    for (parent_cidr, wider, inside) in [
        ("192.0.2.0/24", "192.0.2.1/16", "192.0.2.1/24"),
        ("2001:db8:1::/64", "2001:db8:1::1/48", "2001:db8:1::1/64"),
    ] {
        let prefix = changed(call(
            &store,
            &actor,
            Command::Network(api::Network {
                kind: K::Prefix as i32,
                name: parent_cidr.into(),
                sharing: api::SharedUse::Exclusive as i32,
                cidr: parent_cidr.into(),
                address_space: Some(space.clone()),
                ..Default::default()
            }),
        )?);
        let mut request = api::Network {
            kind: K::IpAddress as i32,
            name: "first available".into(),
            sharing: api::SharedUse::Exclusive as i32,
            parent: Some(Box::new(prefix.clone())),
            cidr: wider.into(),
            next_available: true,
            ..Default::default()
        };
        let before = store.usage()?;
        assert_eq!(
            refused_field(within(
                &store,
                &actor,
                focused(&store, &prefix)?,
                Command::Network(request.clone())
            )),
            ("network.cidr".into(), FieldReason::OutsideParent)
        );
        assert_eq!(store.usage()?, before);
        request.cidr = inside.into();
        let allocated = changed(within(
            &store,
            &actor,
            focused(&store, &prefix)?,
            Command::Network(request),
        )?);
        let mut q = query();
        q.focus = Some(prefix);
        q.kinds = vec![K::IpAddress as i32];
        let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
            panic!("page")
        };
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].target.as_ref(), Some(&allocated));
    }
    Ok(())
}

// A canonical edit cannot make a reconciled address reference point at another address.
#[test]
fn canonical_address_edit_preserves_bound_facts_without_participants() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let mut allocation = api::Network {
        kind: K::IpAddress as i32,
        name: "canonical".into(),
        cidr: "192.0.2.10/32".into(),
        sharing: api::SharedUse::Exclusive as i32,
        address_space: Some(space),
        ..Default::default()
    };
    let canonical = changed(call(&store, &actor, Command::Network(allocation.clone()))?);
    let fact = changed(within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(store.usage()?.revision),
            ..Default::default()
        },
        Command::Address(api::Address {
            address: Some("192.0.2.10".into()),
            binding: Some(canonical.clone()),
            meaning: Some(api::AddressMeaning::Destination as i32),
            ..Default::default()
        }),
    )?);
    assert!(detail(&store, &actor, &canonical)?.participants.is_empty());
    allocation.target = Some(canonical.clone());
    allocation.expected = Some(store.asset(AssetRef::try_from(&canonical)?)?.revision);
    allocation.cidr = "192.0.2.11/32".into();
    let before = store.usage()?;
    let result = call(&store, &actor, Command::Network(allocation.clone()));
    assert!(
        matches!(result, Err(Error::Conflict)),
        "unexpected edit result: {result:?}"
    );
    assert_eq!(store.usage()?, before);
    assert!(
        detail(&store, &actor, &canonical)?
            .item
            .expect("canonical")
            .fields
            .contains(&text_field("cidr", "192.0.2.10/32"))
    );
    assert!(
        detail(&store, &actor, &fact)?
            .item
            .expect("fact")
            .fields
            .contains(&text_field("address", "192.0.2.10"))
    );
    allocation.cidr = "192.0.2.10/32".into();
    allocation.name = "renamed canonical".into();
    call(&store, &actor, Command::Network(allocation))?;
    Ok(())
}

// IPv4 link-local uses the explicit L2 identity; only IPv6 needs a host-local zone.
#[test]
fn link_local_bindings_require_zones_only_for_ipv6() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let link = create(&store, &actor, K::L2Domain, "local link")?;
    for (address, cidr, zone) in [
        ("169.254.1.1", "169.254.1.1/32", None),
        ("fe80::1", "fe80::1/128", Some("en0")),
    ] {
        let canonical = changed(call(
            &store,
            &actor,
            Command::Network(api::Network {
                kind: K::IpAddress as i32,
                name: address.into(),
                sharing: api::SharedUse::Exclusive as i32,
                cidr: cidr.into(),
                address_space: Some(space.clone()),
                link: Some(link.clone()),
                ..Default::default()
            }),
        )?);
        let mut request = api::Address {
            address: Some(address.into()),
            binding: Some(canonical.clone()),
            meaning: Some(api::AddressMeaning::Destination as i32),
            ..Default::default()
        };
        let working = api::WorkingContext {
            expected: Some(store.usage()?.revision),
            ..Default::default()
        };
        if zone.is_some() {
            let before = store.usage()?;
            assert!(matches!(
                within(
                    &store,
                    &actor,
                    working.clone(),
                    Command::Address(request.clone())
                ),
                Err(Error::Incomplete)
            ));
            assert_eq!(store.usage()?, before);
        }
        request.zone = zone.map(str::to_owned);
        let fact = changed(within(&store, &actor, working, Command::Address(request))?);
        let item = detail(&store, &actor, &fact)?.item.expect("bound fact");
        assert!(item.fields.contains(&text_field(
            "binding",
            &format!("{}/{}", canonical.asset_id, canonical.incarnation)
        )));
        assert_eq!(
            item.fields.iter().find(|f| f.name == "zone"),
            zone.map(|z| text_field("zone", z)).as_ref()
        );
    }
    Ok(())
}

// Prefix contexts derive only their declared namespace and enforce containment.
#[test]
fn prefix_creation_remains_visible_without_reselecting_upstream_topology() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "isolated")?;
    let prefix = changed(within(
        &store,
        &actor,
        focused(&store, &space)?,
        Command::Network(api::Network {
            kind: K::Prefix as i32,
            name: "subnet".into(),
            sharing: api::SharedUse::Exclusive as i32,
            cidr: "192.0.2.0/24".into(),
            parent: Some(Box::new(space)),
            ..Default::default()
        }),
    )?);
    let request = api::Network {
        kind: K::IpAddress as i32,
        name: "host".into(),
        sharing: api::SharedUse::Exclusive as i32,
        cidr: "192.0.2.10/32".into(),
        parent: Some(Box::new(prefix.clone())),
        ..Default::default()
    };
    let address = changed(within(
        &store,
        &actor,
        focused(&store, &prefix)?,
        Command::Network(request.clone()),
    )?);
    let mut q = query();
    q.focus = Some(prefix.clone());
    q.kinds = vec![K::IpAddress as i32];
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page");
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&address));
    for search in ["192.0.2.10", "host"] {
        let mut q = query();
        q.focus = Some(prefix.clone());
        q.search = search.into();
        q.kinds = vec![K::IpAddress as i32];
        let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
            panic!("page");
        };
        assert_eq!(page.total, 1, "scoped search {search}");
        assert_eq!(page.items[0].target.as_ref(), Some(&address));
    }
    let before = store.usage()?;
    let mut outside = request;
    outside.cidr = "198.51.100.1/32".into();
    assert_eq!(
        refused_field(within(
            &store,
            &actor,
            focused(&store, &prefix)?,
            Command::Network(outside)
        )),
        ("network.cidr".into(), FieldReason::OutsideParent)
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Equal IPv6 link-local ranges on separate L2 domains must remain distinct.
#[test]
fn link_local_prefix_context_preserves_the_explicit_link_boundary() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let mut prefixes = Vec::new();
    for name in ["first link", "second link"] {
        let link = create(&store, &actor, K::L2Domain, name)?;
        let prefix = changed(call(
            &store,
            &actor,
            Command::Network(api::Network {
                kind: K::Prefix as i32,
                name: name.into(),
                cidr: "fe80::/64".into(),
                address_space: Some(space.clone()),
                sharing: api::SharedUse::Exclusive as i32,
                link: Some(link),
                ..Default::default()
            }),
        )?);
        within(
            &store,
            &actor,
            focused(&store, &prefix)?,
            Command::Network(api::Network {
                kind: K::IpAddress as i32,
                name: name.into(),
                cidr: "fe80::1/128".into(),
                parent: Some(Box::new(prefix.clone())),
                sharing: api::SharedUse::Exclusive as i32,
                ..Default::default()
            }),
        )?;
        prefixes.push(prefix);
    }
    for prefix in prefixes {
        let mut q = query();
        q.focus = Some(prefix);
        q.kinds = vec![K::IpAddress as i32];
        let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
            panic!("page");
        };
        assert_eq!(page.total, 1);
    }
    Ok(())
}

// Canonical admission, assignment and mapping share one transaction; a denied
// assignment must not consume the address or lose the original incomplete fact.
#[test]
fn address_resolution_is_atomic_and_preserves_conflicting_facts() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "namespace")?;
    let interface = create(&store, &actor, K::Interface, "eth0")?;
    let fact = changed(within(
        &store,
        &actor,
        focused(&store, &interface)?,
        Command::Address(api::Address {
            address: Some("192.0.2.20".into()),
            meaning: Some(api::AddressMeaning::Configured as i32),
            parent: Some(interface.clone()),
            ..Default::default()
        }),
    )?);
    let request = api::Address {
        target: Some(fact.clone()),
        expected: Some(1),
        allocation: Some(Box::new(api::Network {
            kind: K::IpAddress as i32,
            name: "canonical".into(),
            cidr: "192.0.2.20/32".into(),
            address_space: Some(space),
            sharing: api::SharedUse::Exclusive as i32,
            ..Default::default()
        })),
        interface: Some(Box::new(interface.clone())),
        ..Default::default()
    };
    let mut limited = actor.clone();
    limited.grants[0].write = Fields::Selected(vec!["name".into(), "binding".into()]);
    limited.grants.push(Grant {
        scope: Scope::Kinds(vec![K::IpAddress]),
        read: Fields::All,
        write: Fields::All,
        writable: true,
    });
    // Settle fixture journal work before measuring the rejected request itself.
    store.diagnostic_database().persist()?;
    let before = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    assert!(matches!(
        within(
            &store,
            &limited,
            api::WorkingContext {
                expected: Some(before.revision),
                ..Default::default()
            },
            Command::Address(request.clone())
        ),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    within(
        &store,
        &actor,
        api::WorkingContext {
            expected: Some(before.revision),
            ..Default::default()
        },
        Command::Address(request),
    )?;
    let accepted = detail(&store, &actor, &fact)?.item.expect("fact");
    let binding = accepted
        .fields
        .iter()
        .find(|f| f.name == "binding")
        .expect("binding");
    let Some(wire::field::Value::Text(binding)) = &binding.value else {
        panic!("binding identity");
    };
    let (asset_id, incarnation) = binding.split_once('/').expect("identity");
    let canonical = wire::AssetRef {
        asset_id: asset_id.into(),
        incarnation: incarnation.into(),
    };
    assert_eq!(
        detail(&store, &actor, &canonical)?.participants[0]
            .interface
            .as_ref(),
        Some(&interface)
    );
    let mut local = actor.clone();
    local.grants = vec![Grant {
        scope: Scope::Targets(vec![AssetRef::try_from(&fact)?]),
        read: Fields::All,
        write: Fields::Selected(vec!["description".into()]),
        writable: true,
    }];
    assert!(
        detail(&store, &local, &fact)?
            .item
            .expect("local fact")
            .fields
            .iter()
            .all(|f| f.name != "binding")
    );
    within(
        &store,
        &local,
        focused(&store, &fact)?,
        Command::Address(api::Address {
            target: Some(fact.clone()),
            expected: Some(2),
            changes: vec![text_field("description", "checked locally")],
            ..Default::default()
        }),
    )?;
    assert!(
        detail(&store, &actor, &fact)?
            .item
            .expect("preserved mapping")
            .fields
            .iter()
            .any(|f| f.name == "binding")
    );
    let other = create(&store, &actor, K::Interface, "other")?;
    let conflicting = changed(within(
        &store,
        &actor,
        focused(&store, &other)?,
        Command::Address(api::Address {
            address: Some("192.0.2.20".into()),
            meaning: Some(api::AddressMeaning::Configured as i32),
            parent: Some(other),
            ..Default::default()
        }),
    )?);
    let before = store.usage()?;
    assert!(matches!(
        within(
            &store,
            &actor,
            api::WorkingContext {
                expected: Some(before.revision),
                ..Default::default()
            },
            Command::Address(api::Address {
                target: Some(conflicting.clone()),
                expected: Some(1),
                binding: Some(canonical),
                ..Default::default()
            })
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(store.usage()?, before);
    assert!(
        detail(&store, &actor, &conflicting)?
            .item
            .expect("preserved fact")
            .fields
            .iter()
            .all(|f| f.name != "binding")
    );
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert!(
        detail(&store, &actor, &fact)?
            .item
            .expect("retained mapping")
            .fields
            .iter()
            .any(|f| f.name == "binding")
    );
    Ok(())
}

// An invalid IPv4 mask must fail during preview, without admitting an unusable
// preview whose acceptance would fail later or write anything outside its parent.
#[test]
fn scoped_address_import_validates_joint_fields_before_acceptance() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let vm = create(&store, &actor, K::VirtualMachine, "guest")?;
    let request = api::Import {
        kind: K::AddressReference as i32,
        parent: Some(vm.clone()),
        source: "interface-facts".into(),
        csv: "external_id,ip,mask\na,192.0.2.5,64\n".into(),
        mappings: vec![
            api::Mapping {
                source: "ip".into(),
                field: "address".into(),
            },
            api::Mapping {
                source: "mask".into(),
                field: "prefix_length".into(),
            },
        ],
        ..Default::default()
    };
    let before = store.usage()?;
    let Reply::Preview(invalid) = within(
        &store,
        &actor,
        focused(&store, &vm)?,
        Command::Import(request.clone()),
    )?
    else {
        panic!("preview");
    };
    assert!(invalid.id.is_none());
    assert!(!invalid.rows[0].diagnostic.is_empty());
    assert_eq!(store.usage()?, before);
    let mut valid = request;
    valid.csv = "external_id,ip,mask\na,192.0.2.5,24\n".into();
    let Reply::Preview(preview) = within(
        &store,
        &actor,
        focused(&store, &vm)?,
        Command::Import(valid),
    )?
    else {
        panic!("preview");
    };
    let id = preview.id.expect("valid preview");
    assert!(matches!(
        within(
            &store,
            &actor,
            api::WorkingContext {
                expected: Some(preview.revision),
                ..Default::default()
            },
            Command::Import(api::Import {
                preview: Some(id.clone()),
                ..Default::default()
            })
        ),
        Err(Error::Conflict)
    ));
    let target = changed(within(
        &store,
        &actor,
        focused(&store, &vm)?,
        Command::Import(api::Import {
            preview: Some(id),
            ..Default::default()
        }),
    )?);
    let known = detail(&store, &actor, &target)?
        .item
        .expect("imported fact");
    assert!(known.fields.contains(&text_field("address", "192.0.2.5")));
    let before = store.usage()?;
    assert!(
        detail(&store, &actor, &vm)?
            .relations
            .iter()
            .any(|r| r.to.as_ref() == Some(&target))
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

fn within(
    store: &Store,
    context: &Context,
    working: api::WorkingContext,
    command: Command,
) -> Result<Reply, Error> {
    store
        .workspace(
            context,
            api::Request {
                command: Some(command),
                working: Some(working),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)
}
fn focused(store: &Store, focus: &wire::AssetRef) -> Result<api::WorkingContext, Error> {
    Ok(api::WorkingContext {
        focus: Some(focus.clone()),
        expected: Some(store.usage()?.revision),
        ..Default::default()
    })
}
fn changed(reply: Reply) -> wire::AssetRef {
    let Reply::Mutation(result) = reply else {
        panic!("mutation");
    };
    result.targets.into_iter().next().expect("changed identity")
}
fn detail(store: &Store, context: &Context, target: &wire::AssetRef) -> Result<api::Detail, Error> {
    let Reply::Detail(result) = within(
        store,
        context,
        focused(store, target)?,
        Command::Read(api::Read {
            target: Some(target.clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err(Error::Corrupt);
    };
    Ok(*result)
}

// A VM form offers local components; neither peers nor the host's network are inherited.
#[test]
fn creation_choices_and_projection_follow_the_resource() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = create(&store, &actor, K::Device, "hypervisor")?;
    let vm = create(&store, &actor, K::VirtualMachine, "guest")?;
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(vm.clone()),
                to: Some(host.clone()),
                kind: wire::RelationKind::RunsOn as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    let working = focused(&store, &vm)?;
    let before = store.usage()?;
    let Reply::Actions(actions) = within(
        &store,
        &actor,
        working.clone(),
        Command::Prepare(api::Prepare {
            view: api::View::Network as i32,
            ..Default::default()
        }),
    )?
    else {
        panic!("actions");
    };
    assert!(
        actions
            .creations
            .iter()
            .any(|a| a.kind == K::Interface as i32)
    );
    assert!(
        actions
            .creations
            .iter()
            .any(|a| a.kind == K::AddressReference as i32)
    );
    assert!(!actions.creations.iter().any(|a| matches!(
        K::try_from(a.kind),
        Ok(K::VirtualMachine | K::AddressSpace | K::Vrf)
    )));
    assert!(
        actions
            .creations
            .iter()
            .all(|a| a.parent.as_ref().and_then(|p| p.target.as_ref()) == Some(&vm))
    );
    assert!(detail(&store, &actor, &vm)?.relations.is_empty());
    assert_eq!(store.usage()?, before);
    let invalid = within(
        &store,
        &actor,
        working.clone(),
        Command::Write(api::Write {
            kind: K::VirtualMachine as i32,
            parent: Some(vm.clone()),
            changes: vec![text_field("name", "peer")],
            ..Default::default()
        }),
    );
    assert!(matches!(invalid, Err(Error::Invalid)));
    let child = changed(within(
        &store,
        &actor,
        working,
        Command::Write(api::Write {
            kind: K::Interface as i32,
            parent: Some(vm.clone()),
            changes: vec![text_field("name", "eth0")],
            ..Default::default()
        }),
    )?);
    let before = store.usage()?;
    assert_eq!(
        refused_field(within(
            &store,
            &actor,
            focused(&store, &child)?,
            Command::Write(api::Write {
                target: Some(child.clone()),
                expected: Some(1),
                kind: K::Interface as i32,
                changes: vec![text_field("serial", "not a physical component")],
                ..Default::default()
            })
        )),
        ("write.changes[0].value".into(), FieldReason::NotApplicable)
    );
    assert_eq!(store.usage()?, before);
    let read = detail(&store, &actor, &vm)?;
    assert_eq!(read.relations.len(), 1);
    assert_eq!(read.relations[0].to.as_ref(), Some(&child));
    assert_eq!(
        detail(&store, &actor, &child)?
            .item
            .expect("interface")
            .fields,
        vec![text_field("name", "eth0")]
    );
    let mut q = query();
    q.view = api::View::Network as i32;
    q.focus = Some(vm.clone());
    let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
        panic!("page");
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&child));
    assert!(matches!(
        within(
            &store,
            &actor,
            focused(&store, &vm)?,
            Command::Write(api::Write {
                target: Some(host),
                expected: Some(1),
                kind: K::Device as i32,
                changes: vec![text_field("name", "hidden underlay")],
                parent: None
            })
        ),
        Err(Error::Denied)
    ));
    Ok(())
}

// Failure to attach a new component must roll back its fields, identity and audit together.
#[test]
fn child_attachment_is_atomic_and_does_not_inherit_grants() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let vm = create(&store, &actor, K::VirtualMachine, "guest")?;
    let mut limited = actor.clone();
    limited.grants = vec![
        Grant {
            scope: Scope::Kinds(vec![K::VirtualMachine]),
            read: Fields::All,
            write: Fields::All,
            writable: true,
        },
        Grant {
            scope: Scope::Kinds(vec![K::Interface]),
            read: Fields::All,
            write: Fields::Selected(vec!["name".into()]),
            writable: true,
        },
    ];
    let before = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    let outcome = within(
        &store,
        &limited,
        focused(&store, &vm)?,
        Command::Write(api::Write {
            kind: K::Interface as i32,
            parent: Some(vm),
            changes: vec![text_field("name", "must roll back")],
            ..Default::default()
        }),
    );
    assert!(matches!(outcome, Err(Error::Denied)));
    assert_eq!(store.usage()?, before);
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let Reply::Page(page) = call(&store, &actor, Command::Query(query()))? else {
        panic!("page");
    };
    assert_eq!(page.total, 1);
    Ok(())
}

// A logical interface can belong to a device while a physical port carries it.
#[test]
fn ownership_and_physical_carriage_are_independent_dimensions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let device = create(&store, &actor, K::Device, "server")?;
    let mut children = Vec::new();
    for (kind, name) in [
        (K::Interface, "host interface"),
        (K::Port, "physical connector"),
    ] {
        children.push(changed(within(
            &store,
            &actor,
            focused(&store, &device)?,
            Command::Write(api::Write {
                kind: kind as i32,
                parent: Some(device.clone()),
                changes: vec![text_field("name", name)],
                ..Default::default()
            }),
        )?));
    }
    within(
        &store,
        &actor,
        api::WorkingContext {
            roots: vec![device],
            expected: Some(store.usage()?.revision),
            focus: None,
        },
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(children[1].clone()),
                to: Some(children[0].clone()),
                kind: wire::RelationKind::Carries as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    Ok(())
}

// Unknown network knowledge is accepted inventory, with no allocation or mask invented.
#[test]
fn address_facts_survive_reopen_without_topology_and_deduplicate_updates() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let first = create(&store, &actor, K::VirtualMachine, "one")?;
    let second = create(&store, &actor, K::VirtualMachine, "two")?;
    let mut references = Vec::new();
    for vm in [&first, &second] {
        let reference = changed(within(
            &store,
            &actor,
            focused(&store, vm)?,
            Command::Address(api::Address {
                address: Some("192.0.2.10".into()),
                parent: Some(vm.clone()),
                meaning: Some(api::AddressMeaning::Configured as i32),
                ..Default::default()
            }),
        )?);
        let read = detail(&store, &actor, &reference)?.item.expect("reference");
        assert_eq!(read.kind, K::AddressReference as i32);
        assert!(read.fields.contains(&text_field("name", "192.0.2.10")));
        assert!(read.fields.iter().all(|f| {
            !["cidr", "address_space", "prefix_length", "routing_context"]
                .contains(&f.name.as_str())
        }));
        references.push(reference);
    }
    assert_ne!(references[0], references[1]);
    let before = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    within(
        &store,
        &actor,
        focused(&store, &references[0])?,
        Command::Address(api::Address {
            target: Some(references[0].clone()),
            expected: Some(1),
            address: Some("192.0.2.10".into()),
            ..Default::default()
        }),
    )?;
    let mut q = query();
    q.search = "192.0.2.10".into();
    let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(page.total, 2);
    q.focus = Some(first);
    let Reply::Page(page) = call(&store, &actor, Command::Query(q.clone()))? else {
        panic!("page");
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&references[0]));
    let mut restricted = actor.clone();
    restricted.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    let Reply::Page(page) = call(&store, &restricted, Command::Query(q))? else {
        panic!("page");
    };
    assert_eq!(page.total, 0);
    assert_eq!(store.usage()?, before);
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert!(
        detail(&store, &actor, &references[0])?
            .item
            .expect("retained reference")
            .fields
            .contains(&text_field("address", "192.0.2.10"))
    );
    Ok(())
}

// Peer edits and removal need an explicit encompassing selection, including unrelated parents.
#[test]
fn peer_relationships_require_the_enclosing_context_for_every_edit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let first = create(&store, &actor, K::Service, "application")?;
    let second = create(&store, &actor, K::Service, "backup")?;
    let third = create(&store, &actor, K::Service, "other team")?;
    let request = api::Relationship {
        relation: Some(wire::Relation {
            from: Some(first.clone()),
            to: Some(second.clone()),
            kind: wire::RelationKind::DependsOn as i32,
            ..Default::default()
        }),
        remove: false,
    };
    let before = store.usage()?;
    assert!(matches!(
        within(
            &store,
            &actor,
            focused(&store, &first)?,
            Command::Relation(request.clone())
        ),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    let enclosing = |store: &Store| {
        Ok::<_, Error>(api::WorkingContext {
            roots: vec![first.clone(), second.clone()],
            expected: Some(store.usage()?.revision),
            focus: None,
        })
    };
    within(
        &store,
        &actor,
        enclosing(&store)?,
        Command::Relation(request.clone()),
    )?;
    let unchanged = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    within(
        &store,
        &actor,
        enclosing(&store)?,
        Command::Relation(request),
    )?;
    assert_eq!(store.usage()?, unchanged);
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    let Reply::Detail(read) = within(
        &store,
        &actor,
        enclosing(&store)?,
        Command::Read(api::Read {
            target: Some(first.clone()),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail");
    };
    let relation = read.relations[0].clone();
    assert!(detail(&store, &actor, &first)?.relations.is_empty());
    let before = store.usage()?;
    let mut changed = relation.clone();
    changed.to = Some(third);
    assert!(matches!(
        within(
            &store,
            &actor,
            enclosing(&store)?,
            Command::Relation(api::Relationship {
                relation: Some(changed),
                remove: false
            })
        ),
        Err(Error::Denied)
    ));
    assert!(matches!(
        within(
            &store,
            &actor,
            focused(&store, &first)?,
            Command::Relation(api::Relationship {
                relation: Some(relation.clone()),
                remove: true
            })
        ),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    within(
        &store,
        &actor,
        enclosing(&store)?,
        Command::Relation(api::Relationship {
            relation: Some(relation),
            remove: true,
        }),
    )?;
    Ok(())
}

// Old context revisions and ambiguous parents cannot accept orphaned children.
#[test]
fn stale_and_multi_root_creation_is_rejected_without_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let first = create(&store, &actor, K::VirtualMachine, "one")?;
    let stale = focused(&store, &first)?;
    let second = create(&store, &actor, K::VirtualMachine, "two")?;
    let before = store.usage()?;
    let write = api::Write {
        kind: K::Interface as i32,
        changes: vec![text_field("name", "eth0")],
        parent: Some(first.clone()),
        ..Default::default()
    };
    assert!(matches!(
        within(&store, &actor, stale, Command::Write(write)),
        Err(Error::Conflict)
    ));
    let working = api::WorkingContext {
        roots: vec![first, second],
        expected: Some(before.revision),
        focus: None,
    };
    assert!(matches!(
        within(
            &store,
            &actor,
            working,
            Command::Write(api::Write {
                kind: K::Interface as i32,
                changes: vec![text_field("name", "eth0")],
                ..Default::default()
            })
        ),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    let missing = store.workspace(
        &actor,
        api::Request {
            command: Some(Command::Write(api::Write {
                kind: K::Device as i32,
                changes: vec![text_field("name", "no context")],
                ..Default::default()
            })),
            working: None,
        },
        100,
    );
    assert!(matches!(missing, Err(Error::Invalid)));
    Ok(())
}
