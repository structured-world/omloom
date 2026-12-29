use super::*;
use api::request::Command as C;
use omloom_store::FieldReason as R;

fn integer(name: &str, value: i64) -> wire::Field {
    wire::Field {
        name: name.into(),
        value: Some(wire::field::Value::Integer(value)),
    }
}
fn write(kind: K, changes: Vec<wire::Field>) -> C {
    C::Write(api::Write {
        kind: kind as i32,
        changes,
        ..Default::default()
    })
}
fn network(kind: K, change: impl FnOnce(&mut api::Network)) -> C {
    let mut value = api::Network {
        kind: kind as i32,
        name: "network".into(),
        sharing: api::SharedUse::Exclusive as i32,
        ..Default::default()
    };
    change(&mut value);
    C::Network(value)
}
fn address(change: impl FnOnce(&mut api::Address)) -> api::Address {
    let mut value = api::Address {
        address: Some("192.0.2.1".into()),
        ..Default::default()
    };
    change(&mut value);
    value
}
fn definition(change: impl FnOnce(&mut api::Definition)) -> api::Definition {
    let mut value = api::Definition {
        name: "Lease".into(),
        r#type: api::FieldType::Text as i32,
        kinds: vec![K::Device as i32],
        ..Default::default()
    };
    change(&mut value);
    value
}

// Every refused form value names its own place in the request, whichever command carries it,
// and a refused request changes nothing.
#[test]
fn refused_values_name_their_place_in_the_command() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let space = create(&store, &actor, K::AddressSpace, "space")?;
    let before = store.usage()?;
    let cases = [
        (
            write(
                K::Device,
                vec![
                    text_field("name", "server"),
                    text_field("serial", &"s".repeat(2049)),
                ],
            ),
            "write.changes[1].value",
            R::TooLong { bytes: 2048 },
        ),
        (
            write(K::Device, vec![text_field("name", "  ")]),
            "write.changes[0].value",
            R::Required,
        ),
        (
            write(
                K::Domain,
                vec![
                    text_field("name", "zone"),
                    text_field("dns_name", "bad name"),
                ],
            ),
            "write.changes[1].value",
            R::InvalidDnsName,
        ),
        (
            write(
                K::Prefix,
                vec![
                    text_field("name", "office"),
                    text_field("cidr", "192.0.2.0/33"),
                ],
            ),
            "write.changes[1].value",
            R::InvalidCidr,
        ),
        (
            write(
                K::AddressReference,
                vec![
                    integer("vlan_tag", 4095),
                    text_field("address", "192.0.2.1"),
                ],
            ),
            "write.changes[0].value",
            R::OutOfRange {
                least: 1,
                most: 4094,
            },
        ),
        // The mask is separate evidence but the mistake sits in the address text.
        (
            write(
                K::AddressReference,
                vec![text_field("address", "192.0.2.1/40")],
            ),
            "write.changes[0].value",
            R::OutOfRange { least: 0, most: 32 },
        ),
        (
            C::Create(api::Create {
                kind: K::Device as i32,
                changes: vec![text_field("name", "server"), integer("drive_bays", -1)],
                ..Default::default()
            }),
            "create.changes[1].value",
            R::Negative,
        ),
        (
            C::Create(api::Create {
                kind: K::Device as i32,
                changes: vec![text_field("name", "server")],
                addresses: vec![
                    api::InitialAddress {
                        address: "192.0.2.1".into(),
                        ..Default::default()
                    },
                    api::InitialAddress {
                        address: "192.0.2".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
            "create.addresses[1].address",
            R::InvalidAddress,
        ),
        // Refused only after the device itself was staged, so nothing may remain.
        (
            C::Create(api::Create {
                kind: K::Device as i32,
                changes: vec![text_field("name", "server")],
                addresses: vec![api::InitialAddress {
                    address: "192.0.2.1".into(),
                    prefix_length: Some(33),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            "create.addresses[0].prefix_length",
            R::OutOfRange { least: 0, most: 32 },
        ),
        (
            C::Address(address(|value| value.zone = Some("eth0".into()))),
            "address.zone",
            R::InvalidZone,
        ),
        (
            C::PreviewAddress(address(|value| {
                value.changes = vec![text_field("description", "edge"), integer("vlan_tag", 0)];
            })),
            "preview_address.changes[1].value",
            R::OutOfRange {
                least: 1,
                most: 4094,
            },
        ),
        (
            C::Address(address(|value| {
                value.prefix_length = Some(24);
                value.broadcast = Some("192.0.2".into());
            })),
            "address.broadcast",
            R::InvalidBroadcast,
        ),
        (
            network(K::Prefix, |value| {
                value.address_space = Some(space.clone());
                value.cidr = "192.0.2.0".into();
            }),
            "network.cidr",
            R::InvalidCidr,
        ),
        (
            network(K::IpAddress, |value| {
                value.address_space = Some(space.clone());
                value.cidr = "fe80::1/64".into();
            }),
            "network.link",
            R::Required,
        ),
        (
            network(K::Vlan, |value| value.vlan_id = Some(4095)),
            "network.vlan_id",
            R::OutOfRange {
                least: 1,
                most: 4094,
            },
        ),
        (
            C::Definition(definition(|value| value.name.clear())),
            "definition.name",
            R::Required,
        ),
        (
            C::Definition(definition(|value| {
                value.r#type = api::FieldType::Choice as i32;
                value.choices = vec!["gold".into(), "gold".into()];
            })),
            "definition.choices[1]",
            R::Duplicate,
        ),
        (
            C::Migration(api::Migration {
                definition: Some(definition(|value| value.kinds.clear())),
                ..Default::default()
            }),
            "migration.definition.kinds",
            R::Required,
        ),
        (
            C::SaveView(api::SaveView {
                view: Some(api::SavedView {
                    name: "v".repeat(101),
                    query: Some(Box::new(query())),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            "save_view.view.name",
            R::TooLong { bytes: 100 },
        ),
    ];
    for (command, path, reason) in cases {
        let result = store.workspace(
            &actor,
            api::Request {
                command: Some(command),
                working: Some(api::WorkingContext {
                    expected: Some(before.revision),
                    ..Default::default()
                }),
            },
            100,
        );
        let Err(Error::InvalidField(violation)) = result else {
            panic!("{path}: {result:?}");
        };
        assert_eq!(violation.path, path);
        assert_eq!(violation.reason, reason, "{path}");
        assert_eq!(store.usage()?, before, "{path}");
    }
    Ok(())
}

// A description must not repeat what was submitted: it travels to logs and other screens.
#[test]
fn refusals_never_repeat_the_submitted_value() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let error = call(
        &store,
        &operator(),
        write(K::Domain, vec![text_field("dns_name", "secret value")]),
    )
    .err()
    .ok_or("accepted")?;
    assert!(!error.to_string().contains("secret"), "{error}");
    assert!(!format!("{error:?}").contains("secret"), "{error:?}");
    Ok(())
}

// A new address can clash with a retained mask the actor may not read. Naming the mask
// would disclose that it exists.
#[test]
fn a_retained_value_is_not_named_as_the_mistake() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let api::reply::Result::Mutation(saved) = call(
        &store,
        &actor,
        C::Address(api::Address {
            address: Some("2001:db8::1".into()),
            prefix_length: Some(64),
            ..Default::default()
        }),
    )?
    else {
        panic!("address");
    };
    let result = call(
        &store,
        &actor,
        C::Address(api::Address {
            target: Some(saved.targets[0].clone()),
            expected: Some(1),
            address: Some("192.0.2.1".into()),
            ..Default::default()
        }),
    );
    assert!(matches!(result, Err(Error::Invalid)), "{result:?}");
    Ok(())
}

// Permission is decided before the value: a refused writer learns nothing about the field.
#[test]
fn a_denied_field_is_not_described() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut actor = operator();
    actor.grants[0].write = Fields::Selected(vec!["name".into()]);
    let result = call(
        &store,
        &actor,
        write(
            K::Device,
            vec![
                text_field("name", "server"),
                text_field("serial", &"s".repeat(2049)),
            ],
        ),
    );
    assert!(matches!(result, Err(Error::Denied)), "{result:?}");
    Ok(())
}
