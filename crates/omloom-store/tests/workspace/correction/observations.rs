use super::*;

fn refreshed(store: &Store, basis: char) -> Result<Vec<wire::AssetRef>, Error> {
    let mut input = super::super::host_import::draft();
    input.report.as_mut().unwrap().source_basis = basis.to_string().repeat(64);
    let accepted = super::super::host_import::accept(
        store,
        &super::super::host_import::preview(store, input.clone())?,
    )?;
    input.report.as_mut().unwrap().observed_at = 200;
    for node in &mut input.report.as_mut().unwrap().findings {
        node.fields
            .push(text_field("description", &format!("Source {basis}")));
    }
    let Reply::HostSourceOptions(options) = call(
        store,
        &operator(),
        Command::HostSources(api::HostSources {
            host: Some(accepted.targets[0].clone()),
            report: input.report.clone(),
            ..Default::default()
        }),
    )?
    else {
        return Err(Error::Corrupt);
    };
    input.source.clear();
    input.refresh = Some(api::HostRefresh {
        host: Some(accepted.targets[0].clone()),
        source_ref: options.sources[0].reference.clone(),
    });
    super::super::host_import::accept(
        store,
        &super::super::host_import::preview(store, input.clone())?,
    )?;
    input.report.as_mut().unwrap().observed_at = 300;
    input.report.as_mut().unwrap().findings[2].fields =
        vec![text_field("name", &format!("Observed {basis}"))];
    input.selection.retain(|m| m.key == "interface/en0");
    super::super::host_import::accept(store, &super::super::host_import::preview(store, input)?)?;
    let source = omloom_contracts::ids::SourceId::generate().to_string();
    for target in &accepted.targets {
        let projection = store.usage()?.revision;
        let mut asset = store.asset(AssetRef::try_from(target).map_err(|_| Error::Corrupt)?)?;
        let revision = asset.revision;
        asset.imported.push(observation(
            &source,
            250,
            vec![text_field("description", &format!("Imported {basis}"))],
        ));
        store.refresh_asset(
            &admit(wire::record::Body::Asset(asset)),
            revision,
            projection,
            "fixture-operator",
            300,
        )?;
    }
    Ok(accepted.targets)
}

fn ordered(mut values: Vec<wire::Observation>) -> Vec<wire::Observation> {
    for value in &mut values {
        value
            .evidence
            .as_mut()
            .unwrap()
            .fields
            .sort_by(|a, b| a.name.cmp(&b.name));
    }
    values.sort_by(|a, b| {
        let a = a.evidence.as_ref().unwrap();
        let b = b.evidence.as_ref().unwrap();
        (&a.source_id, a.observed_at_ms).cmp(&(&b.source_id, b.observed_at_ms))
    });
    values
}

// A connection still tracks its object under the duplicate, so merging that duplicate
// away would leave the object without a resource.
#[test]
fn a_duplicate_adopted_from_a_connection_is_not_merged() -> TestResult {
    use omloom_contracts::ids::ConnectionId;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let accepted = refreshed(&store, 'a')?;
    let retained = &accepted[0];
    let authority = store.asset(AssetRef::try_from(retained)?)?.intended[0]
        .authority_id
        .clone();
    let mut duplicate = asset();
    duplicate.kind = store.asset(AssetRef::try_from(retained)?)?.kind;
    duplicate.intended[0].authority_id = authority;
    let target = duplicate.target.clone().ok_or("target")?;
    let save = |asset: &wire::Asset, expected| {
        store.save_asset(
            &admit(wire::record::Body::Asset(asset.clone())),
            expected,
            "operator",
            300,
        )
    };
    duplicate.sources = vec![wire::SourceIdentity {
        connection_id: ConnectionId::generate().to_string(),
        object: Some(wire::SourceObject {
            object_kind: "qemu".into(),
            object_id: "100".into(),
            incarnation_evidence: Some("first".into()),
        }),
    }];
    save(&duplicate, None)?;
    let before = store.usage()?;
    let attempt = || {
        prepare(
            &store,
            vec![mapping(&target, retained)],
            api::IdentityDecision::DuplicateInstallation,
        )
    };
    assert!(matches!(attempt(), Err(Error::Conflict)));
    assert_eq!(store.usage()?, before);
    // Without that connection nothing else stands in the way.
    duplicate.sources.clear();
    save(&duplicate, Some(1))?;
    attempt()?;
    Ok(())
}

// Undo gives the duplicate back what its sources reported, so it needs every right
// that covers those facts, the listening service's own right included. Each is
// withheld alone: with all of them the same undo succeeds.
#[test]
fn undo_needs_the_right_to_every_source_it_moves_back() -> TestResult {
    const RIGHTS: [&str; 8] = [
        "current_addresses",
        "network_evidence",
        "name",
        "identity_correction",
        "relations",
        "remove",
        "claimed_owner",
        "operator",
    ];
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut hosts = Vec::new();
    for name in ["Retained", "Duplicate"] {
        let device = create(&store, &operator(), K::Device, name)?;
        let os = child(&store, &device, K::SoftwareInstallation, name)?;
        let port = child(&store, &os, K::Interface, name)?;
        hosts.push([device, os, port]);
    }
    let [retained, duplicate] = &hosts[..] else {
        unreachable!("two hosts")
    };
    let service = child(&store, &duplicate[1], K::Service, "Listener")?;
    call(
        &store,
        &operator(),
        Command::InterfaceAddresses(api::InterfaceAddresses {
            interface: Some(duplicate[2].clone()),
            source: "Collector".into(),
            observed_at: 100,
            complete: true,
            addresses: vec![api::CurrentAddress {
                address: "192.0.2.10".into(),
                ..Default::default()
            }],
        }),
    )?;
    call(
        &store,
        &operator(),
        Command::HostNetwork(api::HostNetwork {
            installation: Some(duplicate[1].clone()),
            source: "Collector".into(),
            basis: "boot".into(),
            observed_at: 100,
            socket_coverage: "verified".into(),
            route_coverage: "verified".into(),
            application_coverage: "not collected".into(),
            packet_filter_coverage: "not collected".into(),
            sockets: vec![api::SocketBind {
                service: Some(service.clone()),
                protocol: "tcp".into(),
                family: "IPv4".into(),
                bind: "192.0.2.10".into(),
                port: 443,
                ..Default::default()
            }],
            routes: vec![api::LocalRoute {
                destination: "default".into(),
                family: "IPv4".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
    )?;
    let facts = |target: &wire::AssetRef| -> Result<_, Error> {
        let detail = read(&store, target)?;
        Ok((detail.current_addresses, detail.host_network))
    };
    let before = [facts(&duplicate[1])?, facts(&duplicate[2])?];
    assert_eq!(before[0].1[0].observations.len(), 2);
    let mappings = duplicate
        .iter()
        .zip(retained)
        .map(|(from, to)| mapping(from, to))
        .collect();
    let plan = prepare(
        &store,
        mappings,
        api::IdentityDecision::DuplicateInstallation,
    )?;
    let applied = apply(&store, &plan.id)?;
    assert_eq!(facts(&retained[1])?.1[0].observations.len(), 2);

    let hosts: Vec<_> = hosts
        .iter()
        .flatten()
        .map(AssetRef::try_from)
        .collect::<Result<_, _>>()?;
    let listener = vec![AssetRef::try_from(&service)?];
    // Everything is readable; only the given writes are granted on each side.
    let actor = |on_hosts: Option<&str>, on_service: Option<&str>| {
        let grant = |targets: &Vec<AssetRef>, withheld: Option<&str>| Grant {
            scope: Scope::Targets(targets.clone()),
            read: Fields::All,
            write: Fields::Selected(
                RIGHTS
                    .into_iter()
                    .filter(|right| Some(*right) != withheld)
                    .map(str::to_owned)
                    .collect(),
            ),
            writable: true,
        };
        let mut actor = operator();
        actor.grants = vec![grant(&hosts, on_hosts), grant(&listener, on_service)];
        actor
    };
    let undo = |actor: &Context| {
        call(
            &store,
            actor,
            Command::CorrectIdentity(api::IdentityCorrection {
                undo: Some(applied.id.clone()),
                ..Default::default()
            }),
        )
    };
    let unchanged = store.usage()?;
    for (on_hosts, on_service) in [
        (Some("current_addresses"), None),
        (Some("network_evidence"), None),
        (None, Some("network_evidence")),
    ] {
        let result = undo(&actor(on_hosts, on_service));
        assert!(
            matches!(result, Err(Error::Denied)),
            "{on_hosts:?} {on_service:?}: {result:?}"
        );
        assert_eq!(store.usage()?, unchanged);
    }
    undo(&actor(None, None))?;
    assert_eq!([facts(&duplicate[1])?, facts(&duplicate[2])?], before);
    assert_eq!(facts(&retained[1])?, Default::default());
    assert_eq!(facts(&retained[2])?, Default::default());
    Ok(())
}

// Correcting refreshed duplicates must preserve both source identities and
// partial freshness windows in both evidence layers. Reversal rechecks every
// observed field's rights.
#[test]
fn refreshed_duplicate_correction_preserves_evidence_and_undo() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let retained = refreshed(&store, 'a')?;
    let duplicate = refreshed(&store, 'd')?;
    let before_retained = retained
        .iter()
        .map(|t| read(&store, t).map(|d| (d.observed, d.imported)))
        .collect::<Result<Vec<_>, _>>()?;
    let before_duplicate = duplicate
        .iter()
        .map(|t| read(&store, t).map(|d| (d.observed, d.imported)))
        .collect::<Result<Vec<_>, _>>()?;
    let mappings = duplicate
        .iter()
        .zip(&retained)
        .map(|(a, b)| mapping(a, b))
        .collect::<Vec<_>>();
    let evidence_rows = store.usage()?.rows[Class::Evidence as usize];
    let preview = prepare(
        &store,
        mappings.clone(),
        api::IdentityDecision::DuplicateInstallation,
    )?;
    let applied = apply(&store, &preview.id)?;
    assert_eq!(store.usage()?.rows[Class::Evidence as usize], evidence_rows);
    for index in 0..3 {
        let detail = read(&store, &retained[index])?;
        let mut expected = before_retained[index].0.clone();
        expected.extend(before_duplicate[index].0.clone());
        assert_eq!(ordered(detail.observed), ordered(expected));
        let mut expected = before_retained[index].1.clone();
        expected.extend(before_duplicate[index].1.clone());
        assert_eq!(ordered(detail.imported), ordered(expected));
        assert!(matches!(
            read(&store, &duplicate[index]),
            Err(Error::Missing)
        ));
    }
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    for index in 0..3 {
        let mut expected = before_retained[index].1.clone();
        expected.extend(before_duplicate[index].1.clone());
        assert_eq!(
            ordered(read(&store, &retained[index])?.imported),
            ordered(expected)
        );
    }
    let mut restricted = operator();
    restricted.grants[0].write = Fields::Selected(
        vec![
            "name",
            "identity_correction",
            "relations",
            "remove",
            "identity_evidence",
            "current_addresses",
            "claimed_owner",
            "operator",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    );
    let before = store.usage()?;
    assert!(matches!(
        call(
            &store,
            &restricted,
            Command::CorrectIdentity(api::IdentityCorrection {
                undo: Some(applied.id.clone()),
                ..Default::default()
            })
        ),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    // Read and write revocation are independent: write authority cannot reveal
    // the old description held by the correction's inverse.
    let mut unreadable = operator();
    unreadable.grants[0].read = restricted.grants[0].write.clone();
    assert!(matches!(
        call(
            &store,
            &unreadable,
            Command::CorrectIdentity(api::IdentityCorrection {
                undo: Some(applied.id.clone()),
                ..Default::default()
            })
        ),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    // Moving the sources' mappings back takes the right to identity evidence, and
    // that right is all this actor lacks.
    let Fields::Selected(mut rights) = restricted.grants[0].write.clone() else {
        unreachable!("selected above")
    };
    rights.push("description".into());
    let mut sufficient = operator();
    sufficient.grants[0].write = Fields::Selected(rights.clone());
    rights.retain(|right| right != "identity_evidence");
    for withhold_read in [false, true] {
        let mut actor = operator();
        let grant = &mut actor.grants[0];
        *(if withhold_read {
            &mut grant.read
        } else {
            &mut grant.write
        }) = Fields::Selected(rights.clone());
        assert!(matches!(
            call(
                &store,
                &actor,
                Command::CorrectIdentity(api::IdentityCorrection {
                    undo: Some(applied.id.clone()),
                    ..Default::default()
                })
            ),
            Err(Error::Denied)
        ));
        assert_eq!(store.usage()?, before);
    }
    call(
        &store,
        &sufficient,
        Command::CorrectIdentity(api::IdentityCorrection {
            undo: Some(applied.id),
            ..Default::default()
        }),
    )?;
    for index in 0..3 {
        let retained_detail = read(&store, &retained[index])?;
        let duplicate_detail = read(&store, &duplicate[index])?;
        assert_eq!(
            ordered(retained_detail.observed),
            ordered(before_retained[index].0.clone())
        );
        assert_eq!(
            ordered(duplicate_detail.observed),
            ordered(before_duplicate[index].0.clone())
        );
        assert_eq!(
            ordered(retained_detail.imported),
            ordered(before_retained[index].1.clone())
        );
        assert_eq!(
            ordered(duplicate_detail.imported),
            ordered(before_duplicate[index].1.clone())
        );
    }
    let preview = prepare(
        &store,
        mappings,
        api::IdentityDecision::DuplicateInstallation,
    )?;
    apply(&store, &preview.id)?;
    let mut input = super::super::host_import::draft();
    input.source.clear();
    input.report.as_mut().unwrap().source_basis = "d".repeat(64);
    input.report.as_mut().unwrap().observed_at = 400;
    let Reply::HostSourceOptions(options) = call(
        &store,
        &operator(),
        Command::HostSources(api::HostSources {
            host: Some(retained[0].clone()),
            report: input.report.clone(),
            ..Default::default()
        }),
    )?
    else {
        return Err(Error::Corrupt.into());
    };
    assert_eq!(options.sources.len(), 1);
    input.selection = options.sources[0].matches.clone();
    input.refresh = Some(api::HostRefresh {
        host: Some(retained[0].clone()),
        source_ref: options.sources[0].reference.clone(),
    });
    super::super::host_import::accept(&store, &super::super::host_import::preview(&store, input)?)?;
    for (index, target) in retained.iter().enumerate() {
        let duplicate_source = &before_duplicate[index].0[0]
            .evidence
            .as_ref()
            .unwrap()
            .source_id;
        let retained_source = &before_retained[index].0[0]
            .evidence
            .as_ref()
            .unwrap()
            .source_id;
        assert_ne!(duplicate_source, retained_source);
        let mut values = read(&store, target)?.observed;
        let ids = values
            .iter()
            .map(|o| &o.evidence.as_ref().unwrap().source_id)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            ids.len(),
            2,
            "correction and refresh must not fork evidence sources"
        );
        // Refresh must use this target's relocated source, not another source
        // on the host or the retained identity's independent observations.
        assert!(values.iter().any(|value| {
            let evidence = value.evidence.as_ref().unwrap();
            evidence.observed_at_ms == 400 && &evidence.source_id == duplicate_source
        }));
        values.retain(|value| &value.evidence.as_ref().unwrap().source_id == retained_source);
        assert_eq!(ordered(values), ordered(before_retained[index].0.clone()));
    }
    Ok(())
}
