use super::*;
use api::{reply::Result as Reply, request::Command};
use omloom_store::Class;

pub(super) fn draft() -> api::HostImport {
    api::HostImport {
        source: "Native fixture".into(),
        report: Some(Box::new(api::HostReport {
            version: 1,
            platform: "macos".into(),
            source_basis: "a".repeat(64),
            boot_basis: "b".repeat(64),
            observed_at: 100,
            findings: vec![
                api::HostFinding {
                    key: "hardware".into(),
                    kind: K::Device as i32,
                    fields: vec![text_field("name", "Native host")],
                    ..Default::default()
                },
                api::HostFinding {
                    key: "installation".into(),
                    kind: K::SoftwareInstallation as i32,
                    parent: Some("hardware".into()),
                    fields: vec![text_field("name", "Native OS")],
                    ..Default::default()
                },
                api::HostFinding {
                    key: "interface/en0".into(),
                    kind: K::Interface as i32,
                    parent: Some("installation".into()),
                    fields: vec![text_field("name", "en0")],
                    addresses: vec![api::CurrentAddress {
                        address: "192.0.2.7".into(),
                        prefix_length: Some(24),
                        stability: api::AddressStability::Stable as i32,
                        state: api::AddressState::Preferred as i32,
                    }],
                    addresses_complete: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        })),
        selection: ["hardware", "installation", "interface/en0"]
            .into_iter()
            .map(|key| api::HostSelection {
                key: key.into(),
                target: None,
                kind: None,
            })
            .collect(),
        preview: None,
        network_parts: Vec::new(),
        refresh: None,
    }
}

fn identity_claim(
    kind: api::HostIdentityKind,
    namespace: &str,
    digest: char,
) -> api::HostIdentityClaim {
    api::HostIdentityClaim {
        kind: kind as i32,
        namespace: namespace.into(),
        digest: digest.to_string().repeat(64),
        quality: api::HostIdentityQuality::Reported as i32,
    }
}

// Identity equality is layer-specific evidence, not a host/OS merge. Missing
// later claims retain their exact old collection window rather than freshening.
#[test]
fn host_identity_evidence_is_current_scoped_and_not_freshened_by_omission() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    let report = request.report.as_mut().unwrap();
    report.findings[0].identity.push(identity_claim(
        api::HostIdentityKind::HardwareUuid,
        "apple/platform-uuid",
        'a',
    ));
    report.findings[1].identity.push(identity_claim(
        api::HostIdentityKind::InstallationId,
        "macos/apfs-volume",
        'a',
    ));
    let accepted = accept(&store, &preview(&store, request.clone())?)?;
    let host = accepted.targets[0].clone();
    let installation = accepted.targets[1].clone();
    let read = |target: wire::AssetRef| -> Result<api::Detail, Error> {
        let Reply::Detail(value) = call(
            &store,
            &operator(),
            Command::Read(api::Read {
                target: Some(target),
                ..Default::default()
            }),
        )?
        else {
            return Err(Error::Corrupt);
        };
        Ok(*value)
    };
    let first = read(host.clone())?;
    let os = read(installation)?;
    assert_eq!(first.identity.len(), 1);
    assert_eq!(os.identity.len(), 1);
    assert_ne!(
        first.identity[0].claim.as_ref().unwrap().kind,
        os.identity[0].claim.as_ref().unwrap().kind
    );
    assert_eq!(first.identity[0].observed_at, 100);
    let before = store.usage()?;
    assert!(matches!(
        call(&store, &operator(), Command::HostImport(request.clone()))?,
        Reply::Mutation(_)
    ));
    assert_eq!(
        before,
        store.usage()?,
        "identical claim input writes nothing"
    );
    request.report.as_mut().unwrap().observed_at = 200;
    request.report.as_mut().unwrap().findings[0]
        .identity
        .clear();
    accept(&store, &preview(&store, request)?)?;
    let current = read(host)?;
    assert_eq!(
        first.identity, current.identity,
        "omission does not reattest identity"
    );
    let before = store.usage()?;
    read(accepted.targets[0].clone())?;
    assert_eq!(
        before,
        store.usage()?,
        "reading claims creates no history or touches"
    );
    Ok(())
}

// A source cannot change a claim at the same instant or place installation
// evidence on a hardware identity, even through a forged native report.
#[test]
fn host_identity_rejects_layer_forgery_and_same_instant_equivocation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request.report.as_mut().unwrap().findings[0]
        .identity
        .push(identity_claim(
            api::HostIdentityKind::InstallationId,
            "linux/machine-id",
            'a',
        ));
    let before = store.usage()?;
    assert!(matches!(
        preview(&store, request.clone()),
        Err(Error::Invalid)
    ));
    assert_eq!(before, store.usage()?);
    request.report.as_mut().unwrap().findings[0].identity[0].kind =
        api::HostIdentityKind::HardwareUuid as i32;
    accept(&store, &preview(&store, request.clone())?)?;
    request.report.as_mut().unwrap().findings[0].identity[0].digest = "b".repeat(64);
    let before = store.usage()?;
    assert!(matches!(preview(&store, request), Err(Error::Conflict)));
    assert_eq!(before, store.usage()?);
    Ok(())
}

// Pair comparison reads only the two selected current subjects, applies each
// field's actual rights and cannot freshen evidence or change inventory.
#[test]
fn host_identity_comparison_is_read_only_and_checks_both_subjects() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request.report.as_mut().unwrap().findings[0]
        .identity
        .push(identity_claim(
            api::HostIdentityKind::HardwareUuid,
            "apple/platform-uuid",
            'a',
        ));
    let accepted = accept(&store, &preview(&store, request)?)?;
    let pair = api::CompareHostIdentity {
        left: Some(accepted.targets[0].clone()),
        right: Some(accepted.targets[1].clone()),
        include_relations: false,
    };
    let before = store.usage()?;
    let Reply::HostIdentityComparison(value) = call(
        &store,
        &operator(),
        Command::CompareHostIdentity(pair.clone()),
    )?
    else {
        return Err("comparison".into());
    };
    assert_eq!(value.left.as_ref().unwrap().identity.len(), 1);
    assert!(value.right.as_ref().unwrap().identity.is_empty());
    assert_eq!(value.revision, before.revision);
    assert_eq!(before, store.usage()?);
    let mut restricted = operator();
    restricted.grants[0].read = Fields::Selected(vec!["name".into()]);
    let Reply::HostIdentityComparison(value) = call(
        &store,
        &restricted,
        Command::CompareHostIdentity(pair.clone()),
    )?
    else {
        return Err("restricted comparison".into());
    };
    assert!(
        value.left.unwrap().identity.is_empty(),
        "hidden claims are not disclosed on a readable host"
    );
    restricted.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&accepted.targets[0])?]);
    assert!(matches!(
        call(
            &store,
            &restricted,
            Command::CompareHostIdentity(pair.clone())
        ),
        Err(Error::Denied)
    ));
    assert_eq!(before, store.usage()?);
    let unrelated = create(&store, &operator(), K::Device, "Outside selected scope")?;
    let before = store.usage()?;
    let result = store.workspace(
        &operator(),
        api::Request {
            working: Some(api::WorkingContext {
                roots: vec![unrelated],
                ..Default::default()
            }),
            command: Some(Command::CompareHostIdentity(pair)),
        },
        100,
    );
    assert!(
        matches!(result, Err(Error::Denied)),
        "a broader actor grant cannot silently widen the working context"
    );
    assert_eq!(before, store.usage()?);
    Ok(())
}

// Address replacement follows the existing reviewed mapping, affects only its
// source and cannot move a service's literal bind to the new interface address.
#[test]
fn host_address_preview_is_a_source_local_delta_without_identity_changes() -> TestResult {
    fn detail(store: &Store, target: &wire::AssetRef) -> Result<api::Detail, Error> {
        let Reply::Detail(value) = call(
            store,
            &operator(),
            Command::Read(api::Read {
                target: Some(target.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err(Error::Corrupt);
        };
        Ok(*value)
    }
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request
        .report
        .as_mut()
        .unwrap()
        .findings
        .push(api::HostFinding {
            key: "service".into(),
            kind: K::Service as i32,
            parent: Some("installation".into()),
            fields: vec![text_field("name", "Literal listener")],
            ..Default::default()
        });
    request.selection.push(api::HostSelection {
        key: "service".into(),
        ..Default::default()
    });
    let initial = preview(&store, request.clone()).map_err(|e| format!("initial preview: {e}"))?;
    let accepted = accept(&store, &initial).map_err(|e| format!("initial acceptance: {e}"))?;
    let interface = &accepted.targets[2];
    let service = &accepted.targets[3];
    let address = |value: &str| api::CurrentAddress {
        address: value.into(),
        prefix_length: Some(24),
        stability: api::AddressStability::Stable as i32,
        state: api::AddressState::Preferred as i32,
    };
    call(
        &store,
        &operator(),
        Command::InterfaceAddresses(api::InterfaceAddresses {
            interface: Some(interface.clone()),
            source: "Independent source".into(),
            observed_at: 100,
            addresses: vec![address("192.0.2.8")],
            complete: true,
        }),
    )?;
    store.workspace(
        &operator(),
        api::Request {
            working: Some(api::WorkingContext {
                focus: Some(accepted.targets[1].clone()),
                expected: Some(store.usage()?.revision),
                ..Default::default()
            }),
            command: Some(Command::HostNetwork(api::HostNetwork {
                installation: Some(accepted.targets[1].clone()),
                source: "Listener source".into(),
                observed_at: 100,
                basis: "b".repeat(64),
                sockets: vec![api::SocketBind {
                    service: Some(service.clone()),
                    protocol: "tcp".into(),
                    family: "IPv4".into(),
                    bind: "192.0.2.7".into(),
                    port: 443,
                    ..Default::default()
                }],
                socket_coverage: "verified".into(),
                route_coverage: "not collected".into(),
                application_coverage: "not collected".into(),
                packet_filter_coverage: "not collected".into(),
                ..Default::default()
            })),
        },
        100,
    )?;
    let listener = detail(&store, service)
        .map_err(|e| format!("read listener: {e}"))?
        .host_network;
    assert!(!listener.is_empty());
    let report = request.report.as_mut().unwrap();
    report.observed_at = 200;
    report.findings[2].addresses = vec![address("192.0.2.19")];
    let plan = preview(&store, request.clone()).map_err(|e| format!("replacement preview: {e}"))?;
    let delta = plan.rows[2].addresses.as_ref().ok_or("address delta")?;
    assert_eq!(delta.source, "Native fixture");
    assert_eq!(delta.added, vec![address("192.0.2.19")]);
    assert_eq!(delta.removed, vec![address("192.0.2.7")]);
    assert!(delta.updated.is_empty());
    assert!(delta.complete);
    let mut restricted = operator();
    restricted.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    let before_restricted_review = store.usage()?;
    let Reply::Preview(hidden) = call(&store, &restricted, Command::HostImport(request.clone()))
        .map_err(|e| format!("restricted review: {e}"))?
    else {
        return Err("restricted preview".into());
    };
    assert_eq!(
        hidden.id, plan.id,
        "repeating the same review does not store another copy"
    );
    assert!(
        hidden.rows.iter().all(|row| row.addresses.is_none()),
        "a cached review cannot disclose previously readable addresses after revocation"
    );
    assert_eq!(store.usage()?, before_restricted_review);
    assert_eq!(accept(&store, &plan)?.targets, accepted.targets);
    assert_eq!(detail(&store, service)?.host_network, listener);
    let current = detail(&store, interface)?.current_addresses;
    assert_eq!(current.len(), 2);
    assert!(current.iter().any(
        |s| s.coverage.as_ref().unwrap().source == "Independent source"
            && s.observations[0].value.as_ref().unwrap().address == "192.0.2.8"
    ));
    let report = request.report.as_mut().unwrap();
    report.observed_at = 300;
    report.findings[2].addresses = vec![address("192.0.2.20")];
    report.findings[2].addresses_complete = false;
    let plan = preview(&store, request)?;
    let delta = plan.rows[2].addresses.as_ref().ok_or("partial delta")?;
    assert_eq!(delta.added, vec![address("192.0.2.20")]);
    assert!(delta.removed.is_empty());
    assert!(!delta.complete);
    accept(&store, &plan)?;
    let current = detail(&store, interface)?.current_addresses;
    let native = current
        .iter()
        .find(|s| s.coverage.as_ref().unwrap().source == "Native fixture")
        .ok_or("native source")?;
    assert_eq!(
        native
            .observations
            .iter()
            .map(|v| (v.value.as_ref().unwrap().address.as_str(), v.observed_at))
            .collect::<Vec<_>>(),
        vec![("192.0.2.19", Some(200)), ("192.0.2.20", Some(300))]
    );
    assert_eq!(detail(&store, service)?.host_network, listener);
    Ok(())
}
pub(super) fn preview(store: &Store, request: api::HostImport) -> Result<api::Preview, Error> {
    let Reply::Preview(value) = call(store, &operator(), Command::HostImport(request))? else {
        return Err(Error::Corrupt);
    };
    Ok(value)
}
pub(super) fn accept(store: &Store, preview: &api::Preview) -> Result<api::Mutation, Error> {
    let Reply::Mutation(value) = call(
        store,
        &operator(),
        Command::HostImport(api::HostImport {
            preview: preview.id.clone(),
            ..Default::default()
        }),
    )?
    else {
        return Err(Error::Corrupt);
    };
    Ok(value)
}

// A lost commit reply must be recoverable after the consumed preview is gone.
// Repeating acceptance returns the retained identities without another write.
#[test]
fn consumed_host_preview_returns_retained_outcome_after_reopen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let review = preview(&store, draft())?;
    let first = accept(&store, &review)?;
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    let replay = accept(&store, &review)?;
    assert_eq!(first.targets, replay.targets);
    assert_eq!(first.revision, replay.revision);
    assert_eq!(before, store.usage()?);
    Ok(())
}
// Preview cannot adopt inventory. Acceptance commits the whole selected tree;
// a repeated exact report after reopen must create no writes or duplicate assets.
#[test]
fn reviewed_host_import_is_atomic_and_replay_is_a_noop() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let proposed = preview(&store, draft())?;
    let Reply::Page(page) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("page".into());
    };
    assert_eq!(page.total, 0);
    let accepted = accept(&store, &proposed)?;
    assert_eq!(accepted.targets.len(), 3);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    let Reply::Mutation(result) = call(&store, &operator(), Command::HostImport(draft()))? else {
        return Err("no-op".into());
    };
    assert!(result.targets.is_empty());
    assert_eq!(before, store.usage()?);
    Ok(())
}

fn compose_report(instance: char, observed_at: u64) -> api::HostImport {
    let mut request = draft();
    let report = request.report.as_mut().expect("report");
    report.observed_at = observed_at;
    let runtime = format!("docker/{}", "d".repeat(64));
    let id = instance.to_string().repeat(64);
    let workload = format!("{runtime}/workload/{id}");
    report.findings.extend([
        api::HostFinding {
            key: runtime.clone(),
            kind: K::SoftwareInstallation as i32,
            parent: Some("installation".into()),
            fields: vec![
                text_field("name", "Docker runtime"),
                text_field("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
            ],
            ..Default::default()
        },
        api::HostFinding {
            key: workload.clone(),
            kind: K::Workload as i32,
            parent: Some(runtime.clone()),
            fields: vec![
                text_field("name", &format!("worker-{instance}")),
                text_field("workload_kind", "WORKLOAD_KIND_COMPOSE"),
                text_field("compose_project", "project"),
                text_field("compose_service", "worker"),
            ],
            ..Default::default()
        },
        api::HostFinding {
            key: format!("{runtime}/container/{id}"),
            kind: K::Container as i32,
            parent: Some(workload),
            runtime: Some(runtime),
            fields: vec![
                text_field("name", &format!("worker-{instance}")),
                text_field("runtime_object_id", &id),
                text_field("runtime_lifetime", &observed_at.to_string()),
            ],
            ..Default::default()
        },
    ]);
    request.selection = report
        .findings
        .iter()
        .map(|finding| api::HostSelection {
            key: finding.key.clone(),
            ..Default::default()
        })
        .collect();
    request
}

// Recreated Compose instances have different source-local workload keys. A
// reviewed import must retain the adopted deployment and its accepted fields.
#[test]
fn compose_import_reuses_the_reviewed_workload_after_recreation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let second = accept(&store, &preview(&store, compose_report('b', 200))?)?;
    assert_eq!(first.targets[4], second.targets[4]);
    assert_ne!(first.targets[5], second.targets[5]);
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(first.targets[4].clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("workload detail".into());
    };
    assert!(
        detail
            .item
            .ok_or("workload item")?
            .fields
            .iter()
            .any(|field| field == &text_field("name", "worker-a"))
    );
    let Reply::Page(page) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            kinds: vec![K::Workload as i32],
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("workload page".into());
    };
    assert_eq!(page.total, 1);
    Ok(())
}

// Reusing a deployment during fresh import must preserve the admission checks
// for newly associated source identity, including explicit target selection.
#[test]
fn compose_import_requires_authority_for_fresh_workload_mapping() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let mut actor = operator();
    actor.grants[0].scope = Scope::Kinds(vec![
        K::Device,
        K::SoftwareInstallation,
        K::Interface,
        K::Container,
    ]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::Workload]),
        read: Fields::All,
        write: Fields::Selected(["relations".to_owned()].into_iter().collect()),
        writable: true,
    });
    let before = store.usage()?;
    for explicit in [false, true] {
        let mut request = compose_report('b', 200);
        if explicit {
            request.selection[4].target = Some(first.targets[4].clone());
        }
        assert!(matches!(
            call(&store, &actor, Command::HostImport(request)),
            Err(Error::Denied)
        ));
        assert_eq!(store.usage()?, before);
    }
    actor.grants[1].write = Fields::Selected(
        [
            "relations",
            "name",
            "workload_kind",
            "compose_project",
            "compose_service",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    );
    for explicit in [false, true] {
        let mut request = compose_report('b', 200);
        if explicit {
            request.selection[4].target = Some(first.targets[4].clone());
        }
        assert!(matches!(
            call(&store, &actor, Command::HostImport(request)),
            Err(Error::Denied)
        ));
        assert_eq!(store.usage()?, before);
    }
    Ok(())
}

// Restricted launch evidence never establishes that an adopted deployment differs.
#[test]
fn compose_import_abstains_when_launch_fields_are_restricted() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut initial = compose_report('a', 100);
    initial.report.as_mut().unwrap().findings[4]
        .fields
        .push(text_field("working_directory", "/first"));
    accept(&store, &preview(&store, initial)?)?;
    for hidden in ["workload_kind", "compose_project", "compose_service"] {
        let mut actor = operator();
        actor.grants[0].scope = Scope::Kinds(vec![
            K::Device,
            K::SoftwareInstallation,
            K::Container,
            K::Interface,
        ]);
        actor.grants.push(Grant {
            scope: Scope::Kinds(vec![K::Workload]),
            read: Fields::Selected(
                [
                    "name",
                    "workload_kind",
                    "compose_project",
                    "compose_service",
                    "working_directory",
                    "relations",
                    "identity_evidence",
                ]
                .into_iter()
                .filter(|name| *name != hidden)
                .map(str::to_owned)
                .collect(),
            ),
            write: Fields::All,
            writable: true,
        });
        let before = store.usage()?;
        assert!(matches!(
            call(
                &store,
                &actor,
                Command::HostImport(compose_report('b', 200))
            ),
            Err(Error::Denied)
        ));
        assert_eq!(store.usage()?, before);
        if hidden == "workload_kind" {
            let mut distinct = compose_report('c', 300);
            let fields = &mut distinct.report.as_mut().unwrap().findings[4].fields;
            *fields
                .iter_mut()
                .find(|field| field.name == "compose_project")
                .ok_or("project")? = text_field("compose_project", "other-project");
            let Reply::Preview(preview) = call(&store, &actor, Command::HostImport(distinct))?
            else {
                return Err("distinct deployment preview".into());
            };
            assert!(
                preview.rows[4]
                    .change
                    .as_ref()
                    .is_some_and(|change| change.target.is_none())
            );
            let mut distinct = compose_report('d', 400);
            distinct.report.as_mut().unwrap().findings[4]
                .fields
                .push(text_field("working_directory", "/second"));
            let Reply::Preview(preview) = call(&store, &actor, Command::HostImport(distinct))?
            else {
                return Err("distinct working directory preview".into());
            };
            assert!(
                preview.rows[4]
                    .change
                    .as_ref()
                    .is_some_and(|change| change.target.is_none())
            );
        }
    }
    Ok(())
}

// A response lost after recording within an enclosing branch is recoverable
// through the same command and the same working context.
#[test]
fn compose_discovery_replays_under_enclosing_focus() -> TestResult {
    for focus_index in [0, 3] {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
        let host = &first.targets[0];
        let workload = &first.targets[4];
        refresh_compose(&store, host, compose_report('b', 200))?;
        let page = recreation_page(&store, &operator(), workload)?;
        let request = api::Request {
            command: Some(Command::RecordContainer(api::ContainerRecording {
                discovery_candidate: Some(page.candidates[0].id.clone()),
                source: Some(workload.clone()),
                workload: Some(workload.clone()),
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                roots: vec![host.clone()],
                focus: Some(first.targets[focus_index].clone()),
                expected: Some(page.revision),
            }),
        };
        let result = store.workspace(&operator(), request.clone(), 100)?;
        let before = store.usage()?;
        assert_eq!(store.workspace(&operator(), request, 100)?, result);
        assert_eq!(store.usage()?, before);
    }
    Ok(())
}

// Source mapping writes use the target's identity-evidence authority.
#[test]
fn compose_discovery_requires_identity_evidence_write_grant() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let workload = &first.targets[4];
    refresh_compose(&store, &first.targets[0], compose_report('b', 200))?;
    let page = recreation_page(&store, &operator(), workload)?;
    let request = api::Request {
        command: Some(Command::RecordContainer(api::ContainerRecording {
            discovery_candidate: Some(page.candidates[0].id.clone()),
            source: Some(workload.clone()),
            workload: Some(workload.clone()),
            ..Default::default()
        })),
        working: Some(api::WorkingContext {
            roots: vec![workload.clone()],
            expected: Some(page.revision),
            ..Default::default()
        }),
    };
    let before = store.usage()?;
    for restricted in [K::Workload, K::Container] {
        let mut actor = operator();
        actor.grants[0].scope = Scope::Kinds(
            [
                K::Device,
                K::SoftwareInstallation,
                K::Container,
                K::Interface,
                K::Workload,
            ]
            .into_iter()
            .filter(|kind| *kind != restricted)
            .collect(),
        );
        actor.grants.push(Grant {
            scope: Scope::Kinds(vec![restricted]),
            read: Fields::All,
            write: Fields::Selected(
                [
                    "relations",
                    "name",
                    "runtime_object_id",
                    "runtime_lifetime",
                    "image_digest",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            ),
            writable: true,
        });
        assert!(
            matches!(store.workspace(&actor, request.clone(), 100), Err(Error::Rejected(cause)) if matches!(*cause, Error::Denied))
        );
        assert_eq!(store.usage()?, before);
    }
    store.workspace(&operator(), request, 100)?;
    Ok(())
}

// Review capacity must not prevent a selected accepted runtime from refreshing.
#[test]
fn compose_refresh_continues_when_source_review_is_full() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let other_runtime = |mut request: api::HostImport| {
        let old = format!("docker/{}", "d".repeat(64));
        let new = format!("docker/{}", "e".repeat(64));
        for finding in request.report.as_mut().unwrap().findings.iter_mut().skip(3) {
            finding.key = finding.key.replace(&old, &new);
            finding.parent = finding.parent.take().map(|value| value.replace(&old, &new));
            finding.runtime = finding
                .runtime
                .take()
                .map(|value| value.replace(&old, &new));
        }
        request.selection = request
            .report
            .as_ref()
            .unwrap()
            .findings
            .iter()
            .map(|finding| api::HostSelection {
                key: finding.key.clone(),
                ..Default::default()
            })
            .collect();
        request
    };
    let mut initial = compose_report('a', 100);
    initial.report.as_mut().unwrap().findings.extend(
        other_runtime(compose_report('c', 100))
            .report
            .unwrap()
            .findings
            .into_iter()
            .skip(3),
    );
    initial.selection = initial
        .report
        .as_ref()
        .unwrap()
        .findings
        .iter()
        .map(|finding| api::HostSelection {
            key: finding.key.clone(),
            ..Default::default()
        })
        .collect();
    let first = accept(&store, &preview(&store, initial)?)?;
    let host = &first.targets[0];
    let mut observation = compose_report('b', 200);
    let report = observation.report.as_mut().unwrap();
    let template = report.findings.split_off(4);
    for instance in 1..=32 {
        let id = format!("{instance:064x}");
        for mut finding in template.clone() {
            finding.key = finding.key.replace(&"b".repeat(64), &id);
            finding.parent = finding
                .parent
                .map(|value| value.replace(&"b".repeat(64), &id));
            for field in &mut finding.fields {
                if field.name == "runtime_object_id" {
                    *field = text_field("runtime_object_id", &id);
                }
            }
            report.findings.push(finding);
        }
    }
    refresh_compose(&store, host, observation)?;
    let page = recreation_page(&store, &operator(), &first.targets[4])?;
    store.workspace(
        &operator(),
        api::Request {
            command: Some(Command::DismissContainerRecreation(
                api::DismissContainerRecreation {
                    candidate: page.candidates[0].id.clone(),
                },
            )),
            working: Some(api::WorkingContext {
                roots: vec![first.targets[4].clone()],
                expected: Some(page.revision),
                ..Default::default()
            }),
        },
        100,
    )?;
    let original = recreation_page(&store, &operator(), &first.targets[4])?;
    assert_eq!(original.candidates.len(), 25);
    let before = store.usage()?;
    let result = refresh_compose(&store, host, other_runtime(compose_report('f', 300)))?;
    assert!(result.revision > before.revision);
    assert_eq!(
        recreation_page(&store, &operator(), &first.targets[4])?.candidates,
        original.candidates
    );
    assert!(
        recreation_page(&store, &operator(), &first.targets[7])?
            .candidates
            .is_empty()
    );
    let mut cleared = compose_report('a', 100);
    cleared.report.as_mut().unwrap().observed_at = 400;
    refresh_compose(&store, host, cleared)?;
    let mut next = other_runtime(compose_report('f', 300));
    next.report.as_mut().unwrap().observed_at = 500;
    refresh_compose(&store, host, next)?;
    assert_eq!(
        recreation_page(&store, &operator(), &first.targets[7])?
            .candidates
            .len(),
        1
    );
    Ok(())
}

// Review rows share the ordinary preview budget. Optional discovery must not
// consume the selected refresh's admission or block it at commit.
#[test]
fn compose_refresh_continues_when_shared_review_budget_is_full() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut policy = policy();
    policy.classes[Class::Review as usize].rows = 1;
    let store = Store::open(dir.path(), policy)?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let mut observation = compose_report('b', 200);
    observation.report.as_mut().unwrap().findings.extend(
        compose_report('c', 200)
            .report
            .unwrap()
            .findings
            .into_iter()
            .skip(4),
    );
    let before = store.usage()?;
    let result = refresh_compose(&store, &first.targets[0], observation)?;
    assert!(result.revision > before.revision);
    assert_eq!(
        recreation_page(&store, &operator(), &first.targets[4])?
            .candidates
            .len(),
        1
    );
    assert_eq!(store.usage()?.rows[Class::Review as usize], 1);
    let mut complete = compose_report('a', 100);
    complete.report.as_mut().unwrap().observed_at = 300;
    let result = refresh_compose(&store, &first.targets[0], complete)?;
    assert!(result.revision > before.revision);
    assert!(
        recreation_page(&store, &operator(), &first.targets[4])?
            .candidates
            .is_empty()
    );
    Ok(())
}

// Source-scoped scan admission cannot discard an unrelated discovery proposal.
#[test]
fn scan_review_preserves_unrelated_discovery_at_capacity() -> TestResult {
    use omloom_contracts::ids::{CandidateId, ConnectionId, SourceId};
    let dir = tempfile::tempdir()?;
    let mut policy = policy();
    policy.classes[Class::Review as usize].rows = 2;
    let store = Store::open(dir.path(), policy)?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    refresh_compose(&store, &first.targets[0], compose_report('b', 200))?;
    assert_eq!(store.usage()?.rows[Class::Review as usize], 1);
    let connection = ConnectionId::generate();
    let scan = store.start_scan(connection, None)?;
    let batch = wire::ScanBatch {
        scan_id: scan.scan.to_string(),
        connection_id: connection.to_string(),
        cursor: "page".into(),
        completeness: wire::ScanCompleteness::Partial as i32,
        candidates: vec![wire::ScanCandidate {
            candidate_id: CandidateId::generate().to_string(),
            source: Some(wire::SourceObject {
                object_kind: "qemu".into(),
                object_id: "vm".into(),
                ..Default::default()
            }),
            kind: K::VirtualMachine as i32,
            evidence: Some(wire::Evidence {
                source_id: SourceId::generate().to_string(),
                observed_at_ms: 100,
                valid_until_ms: 1000,
                fields: vec![text_field("name", "review")],
                ..Default::default()
            }),
        }],
        ..Default::default()
    };
    let before = store.usage()?;
    let proposals = recreation_page(&store, &operator(), &first.targets[4])?.candidates;
    let page = admit(wire::record::Body::Scan(batch));
    assert!(matches!(store.ingest_scan(&page, 100), Err(Error::Limit)));
    assert_eq!(store.usage()?, before);
    assert_eq!(store.scan_state(connection)?, scan);
    assert_eq!(
        recreation_page(&store, &operator(), &first.targets[4])?.candidates,
        proposals
    );
    let mut complete = compose_report('a', 100);
    complete.report.as_mut().unwrap().observed_at = 300;
    refresh_compose(&store, &first.targets[0], complete)?;
    store.ingest_scan(&page, 100)?;
    let scan = store.scan_state(connection)?;
    let usage = store.usage()?;
    assert_eq!(scan.review_rows, 2);
    assert_eq!(scan.review_rows, usage.rows[Class::Review as usize]);
    assert_eq!(scan.review_bytes, usage.bytes[Class::Review as usize]);
    assert_eq!(
        store.candidate(connection, "qemu", "vm", 100)?.kind,
        K::VirtualMachine as i32
    );
    let mut cursor = None;
    loop {
        cursor = store.cleanup_reviews(1000, cursor.as_deref())?.cursor;
        if cursor.is_none() {
            break;
        }
    }
    let scan = store.scan_state(connection)?;
    assert_eq!((scan.review_rows, scan.review_bytes), (0, 0));
    Ok(())
}

// Reattesting a pending discovery advances its observation window without
// replacing the material report, even across a source reboot.
#[cfg(feature = "diagnostics")]
#[test]
fn compose_pending_recreation_keeps_material_payload() -> TestResult {
    use coordinode_core::graph::types::Value;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let host = &first.targets[0];
    let workload = &first.targets[4];
    let mut observation = compose_report('b', 200);
    observation.report.as_mut().unwrap().findings[4]
        .fields
        .push(text_field(
            "working_directory",
            &format!("/{}", "x".repeat(200)),
        ));
    refresh_compose_at(&store, host, observation.clone(), 100)?;
    let candidate = recreation_page(&store, &operator(), workload)?
        .candidates
        .into_iter()
        .next()
        .ok_or("candidate")?;
    let payload = || -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
        let rows = store
            .diagnostic_database()
            .execute_cypher_shared(
                "MATCH (n:OmContainerRecreation {candidate_id:$key}) RETURN n.report AS payload",
                Some(std::collections::HashMap::from([(
                    "key".into(),
                    Value::String(candidate.id.clone()),
                )])),
                None,
                None,
                None,
            )?
            .rows;
        let Some(Value::Binary(bytes)) = rows.first().and_then(|row| row.get("payload")) else {
            return Err("candidate payload".into());
        };
        Ok(bytes.clone())
    };
    let original = payload()?;
    observation.report.as_mut().unwrap().observed_at = 300;
    observation.report.as_mut().unwrap().boot_basis = "c".repeat(64);
    for finding in observation
        .report
        .as_mut()
        .unwrap()
        .findings
        .iter_mut()
        .skip(4)
    {
        finding.fields.reverse();
    }
    refresh_compose_at(&store, host, observation.clone(), 200)?;
    let working = api::WorkingContext {
        roots: vec![workload.clone()],
        ..Default::default()
    };
    let now = 100 + policy().review_age_ms + 1;
    let Reply::ContainerRecreationPage(page) = store
        .workspace(
            &operator(),
            api::Request {
                command: Some(Command::ContainerRecreations(
                    api::ContainerRecreationQuery::default(),
                )),
                working: Some(working.clone()),
            },
            now,
        )?
        .result
        .ok_or(Error::Corrupt)?
    else {
        return Err("recreation page".into());
    };
    let current = page.candidates.first().ok_or("current candidate")?;
    assert_eq!(current.id, candidate.id);
    assert_eq!(current.observed_at, 300);
    assert_eq!(payload()?, original);
    let Reply::Mutation(accepted) = store
        .workspace(
            &operator(),
            api::Request {
                command: Some(Command::RecordContainer(api::ContainerRecording {
                    discovery_candidate: Some(candidate.id.clone()),
                    source: Some(workload.clone()),
                    workload: Some(workload.clone()),
                    ..Default::default()
                })),
                working: Some(api::WorkingContext {
                    expected: Some(page.revision),
                    ..working
                }),
            },
            now,
        )?
        .result
        .ok_or(Error::Corrupt)?
    else {
        return Err("recording".into());
    };
    let rows = store
        .diagnostic_database()
        .execute_cypher_shared(
            "MATCH (n:OmRow {parent:$parent}) RETURN n.vtext AS boot",
            Some(std::collections::HashMap::from([(
                "parent".into(),
                Value::String(format!(
                    "asset/{}/host-mappings",
                    accepted.targets[0].asset_id
                )),
            )])),
            None,
            None,
            None,
        )?
        .rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("boot"), Some(&Value::String("c".repeat(64))));
    // Replaying the latest source report after review must retain the accepted identities.
    refresh_compose_at(&store, host, observation, now + 1)?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    Ok(())
}

// Review pages must remain below the reply budget with substantial permitted
// association detail, and continuations must retain every candidate.
#[test]
fn compose_recreation_pages_respect_reply_bytes() -> TestResult {
    use prost::Message;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut initial = compose_report('a', 100);
    let report = initial.report.as_mut().unwrap();
    let runtime = report.findings[3].key.clone();
    report.findings.truncate(4);
    for group in 0..3 {
        let parent = format!("{runtime}/workload/group-{group}");
        report.findings.push(api::HostFinding {
            key: parent.clone(),
            kind: K::Workload as i32,
            parent: Some(runtime.clone()),
            fields: vec![
                text_field("name", &format!("Deployment {group}")),
                text_field("workload_kind", "WORKLOAD_KIND_COMPOSE"),
                text_field("compose_project", "project"),
                text_field("compose_service", &format!("worker-{group}")),
            ],
            ..Default::default()
        });
        for index in 1..=20 {
            let id = format!("{:064x}", group * 20 + index);
            report.findings.push(api::HostFinding {
                key: format!("{runtime}/container/{id}"),
                kind: K::Container as i32,
                parent: Some(parent.clone()),
                runtime: Some(runtime.clone()),
                fields: vec![
                    text_field("name", &"x".repeat(160)),
                    text_field("runtime_object_id", &id),
                    text_field("runtime_lifetime", "100"),
                    text_field("image_digest", &format!("sha256:{}", "a".repeat(64))),
                ],
                ..Default::default()
            });
        }
    }
    initial.selection = report
        .findings
        .iter()
        .map(|finding| api::HostSelection {
            key: finding.key.clone(),
            ..Default::default()
        })
        .collect();
    let first = accept(&store, &preview(&store, initial)?)?;
    for index in [4, 25, 46] {
        let target = &first.targets[index];
        let Reply::Detail(detail) = call(
            &store,
            &operator(),
            Command::Read(api::Read {
                target: Some(target.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err("workload".into());
        };
        let item = detail.item.ok_or("workload item")?;
        assert_eq!(item.kind, K::Workload as i32);
        call(
            &store,
            &operator(),
            Command::Write(api::Write {
                target: Some(target.clone()),
                expected: Some(item.revision),
                kind: K::Workload as i32,
                changes: vec![text_field("compose_service", "worker")],
                ..Default::default()
            }),
        )?;
    }
    let mut next = compose_report('b', 200);
    let report = next.report.as_mut().unwrap();
    let template = report.findings.split_off(4);
    for index in 100..125 {
        let id = format!("{index:064x}");
        for mut finding in template.clone() {
            finding.key = finding.key.replace(&"b".repeat(64), &id);
            finding.parent = finding
                .parent
                .map(|value| value.replace(&"b".repeat(64), &id));
            for field in &mut finding.fields {
                if field.name == "runtime_object_id" {
                    *field = text_field("runtime_object_id", &id);
                }
            }
            report.findings.push(finding);
        }
    }
    refresh_compose(&store, &first.targets[0], next)?;
    let mut cursor = None;
    let mut seen = std::collections::BTreeSet::new();
    let mut pages = 0;
    loop {
        let reply = store.workspace(
            &operator(),
            api::Request {
                command: Some(Command::ContainerRecreations(
                    api::ContainerRecreationQuery {
                        cursor,
                        ..Default::default()
                    },
                )),
                working: Some(api::WorkingContext {
                    roots: vec![first.targets[3].clone()],
                    ..Default::default()
                }),
            },
            100,
        )?;
        assert!(reply.encoded_len() <= 512 * 1024);
        let Some(Reply::ContainerRecreationPage(page)) = reply.result else {
            return Err("review page".into());
        };
        pages += 1;
        for candidate in page.candidates {
            assert_eq!(candidate.associations.len(), 3);
            assert!(seen.insert(candidate.id));
        }
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
        assert!(pages < 25);
    }
    assert_eq!(seen.len(), 25);
    assert!(pages > 1);
    Ok(())
}

fn refresh_compose(
    store: &Store,
    host: &wire::AssetRef,
    request: api::HostImport,
) -> Result<api::Mutation, Error> {
    refresh_compose_at(store, host, request, 100)
}

fn refresh_compose_at(
    store: &Store,
    host: &wire::AssetRef,
    request: api::HostImport,
    now: u64,
) -> Result<api::Mutation, Error> {
    refresh_compose_as(store, &operator(), host, request, now)
}

fn refresh_compose_as(
    store: &Store,
    actor: &Context,
    host: &wire::AssetRef,
    mut request: api::HostImport,
    now: u64,
) -> Result<api::Mutation, Error> {
    let report = request.report.as_mut().expect("report");
    if !report
        .coverage
        .iter()
        .any(|coverage| coverage.module == "docker")
    {
        report.coverage.push(api::CollectionCoverage {
            module: "docker".into(),
            status: "verified".into(),
            detail: "Native Docker listing".into(),
        });
    }
    let call = |command| {
        store
            .workspace(
                actor,
                api::Request {
                    command: Some(command),
                    working: Some(api::WorkingContext::default()),
                },
                now,
            )?
            .result
            .ok_or(Error::Corrupt)
    };
    let Reply::HostSourceOptions(options) = call(Command::HostSources(api::HostSources {
        host: Some(host.clone()),
        report: request.report.clone(),
        ..Default::default()
    }))?
    else {
        return Err(Error::Corrupt);
    };
    let source = options.sources.into_iter().next().ok_or(Error::Missing)?;
    request.source.clear();
    request.refresh = Some(api::HostRefresh {
        host: Some(host.clone()),
        source_ref: source.reference,
    });
    request.selection = source.matches;
    match call(Command::HostImport(request))? {
        Reply::Preview(p) => match call(Command::HostImport(api::HostImport {
            preview: p.id,
            ..Default::default()
        }))? {
            Reply::Mutation(m) => Ok(m),
            _ => Err(Error::Corrupt),
        },
        Reply::Mutation(m) => Ok(m),
        _ => Err(Error::Corrupt),
    }
}

// Review detail expires, but a dismissal of unchanged current evidence must
// survive cleanup and prevent the next scan from reintroducing that question.
#[test]
fn compose_dismissal_survives_review_cleanup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let host = &first.targets[0];
    let workload = &first.targets[4];
    refresh_compose(&store, host, compose_report('b', 200))?;
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 1);
    let dismiss = api::Request {
        command: Some(Command::DismissContainerRecreation(
            api::DismissContainerRecreation {
                candidate: page.candidates[0].id.clone(),
            },
        )),
        working: Some(api::WorkingContext {
            roots: vec![workload.clone()],
            expected: Some(page.revision),
            ..Default::default()
        }),
    };
    let mut reader = operator();
    reader.grants[0].writable = false;
    assert_eq!(
        recreation_page(&store, &reader, workload)?.candidates.len(),
        1
    );
    assert!(matches!(
        store.workspace(&reader, dismiss.clone(), 100),
        Err(Error::Denied)
    ));
    let before = store.usage()?;
    store.workspace(&operator(), dismiss, 100)?;
    let after = store.usage()?;
    assert_eq!(
        before.rows[Class::Review as usize],
        after.rows[Class::Review as usize] + 1
    );
    assert_eq!(
        before.rows[Class::Inventory as usize] + 1,
        after.rows[Class::Inventory as usize]
    );
    assert!(
        before.bytes[Class::Review as usize] - after.bytes[Class::Review as usize]
            > after.bytes[Class::Inventory as usize] - before.bytes[Class::Inventory as usize]
    );
    let now = 100 + policy().review_age_ms + 1;
    let mut cursor = None;
    loop {
        cursor = store.cleanup_reviews(now, cursor.as_deref())?.cursor;
        if cursor.is_none() {
            break;
        }
    }
    let mut same = compose_report('b', 200);
    same.report.as_mut().unwrap().observed_at = 300;
    refresh_compose_at(&store, host, same, now)?;
    let Reply::ContainerRecreationPage(page) = store
        .workspace(
            &operator(),
            api::Request {
                command: Some(Command::ContainerRecreations(
                    api::ContainerRecreationQuery::default(),
                )),
                working: Some(api::WorkingContext {
                    roots: vec![workload.clone()],
                    ..Default::default()
                }),
            },
            now,
        )?
        .result
        .ok_or(Error::Corrupt)?
    else {
        return Err("recreation page".into());
    };
    assert!(page.candidates.is_empty());
    Ok(())
}

// The commands share one preview per actor. Only the command that prepared it
// may read its proposal, and a refused attempt leaves it ready to accept.
#[test]
fn a_preview_is_accepted_only_by_the_command_that_prepared_it() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let import = |request| call(&store, &operator(), Command::Import(request));
    let host = |id: &str| {
        call(
            &store,
            &operator(),
            Command::HostImport(api::HostImport {
                preview: Some(id.into()),
                ..Default::default()
            }),
        )
    };
    let correction = |id: &str| {
        call(
            &store,
            &operator(),
            Command::CorrectIdentity(api::IdentityCorrection {
                preview: Some(id.into()),
                ..Default::default()
            }),
        )
    };
    let Reply::Preview(csv) = import(api::Import {
        csv: "external_id,name\nedge-1,Edge".into(),
        source: "register".into(),
        kind: K::Device as i32,
        mappings: vec![api::Mapping {
            source: "name".into(),
            field: "name".into(),
        }],
        ..Default::default()
    })?
    else {
        return Err("preview".into());
    };
    let id = csv.id.ok_or("preview ID")?;
    let before = store.usage()?;
    assert!(matches!(host(&id), Err(Error::Rejected(cause)) if matches!(*cause, Error::Conflict)));
    assert!(matches!(correction(&id), Err(Error::Conflict)));
    assert_eq!(store.usage()?, before);
    import(api::Import {
        preview: Some(id),
        ..Default::default()
    })?;

    let native = preview(&store, draft())?;
    let id = native.id.clone().ok_or("preview ID")?;
    let before = store.usage()?;
    assert!(matches!(
        import(api::Import {
            preview: Some(id.clone()),
            ..Default::default()
        }),
        Err(Error::Conflict)
    ));
    assert!(matches!(correction(&id), Err(Error::Conflict)));
    assert_eq!(store.usage()?, before);
    accept(&store, &native)?;
    Ok(())
}

// Replicas remain independent review rows. Partial coverage cannot establish
// disappearance, while a later complete listing supersedes unseen candidates.
#[test]
fn compose_refresh_keeps_overlap_and_abstains_across_runtimes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let host = &first.targets[0];
    let workload = &first.targets[4];
    let mut overlap = compose_report('b', 200);
    overlap.report.as_mut().unwrap().findings.extend(
        compose_report('c', 200)
            .report
            .unwrap()
            .findings
            .into_iter()
            .skip(4),
    );
    refresh_compose(&store, host, overlap)?;
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 2);
    for candidate in &page.candidates {
        assert_eq!(candidate.associations.len(), 1);
        assert_eq!(candidate.associations[0].former_instances.len(), 1);
        assert_eq!(
            candidate.associations[0].former_instances[0]
                .target
                .as_ref(),
            Some(&first.targets[5])
        );
    }
    let mut partial = compose_report('a', 100);
    let report = partial.report.as_mut().unwrap();
    report.observed_at = 300;
    report.coverage.push(api::CollectionCoverage {
        module: "docker".into(),
        status: "partial".into(),
        detail: "Incomplete listing".into(),
    });
    refresh_compose(&store, host, partial.clone())?;
    assert_eq!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .len(),
        2
    );
    let report = partial.report.as_mut().unwrap();
    report.observed_at = 400;
    report.coverage.clear();
    refresh_compose(&store, host, partial)?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );

    let mut foreign = compose_report('e', 500);
    let report = foreign.report.as_mut().unwrap();
    let old = format!("docker/{}", "d".repeat(64));
    let new = format!("docker/{}", "f".repeat(64));
    for finding in report.findings.iter_mut().skip(3) {
        finding.key = finding.key.replace(&old, &new);
        finding.parent = finding.parent.take().map(|value| value.replace(&old, &new));
        finding.runtime = finding
            .runtime
            .take()
            .map(|value| value.replace(&old, &new));
    }
    refresh_compose(&store, host, foreign)?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    let Reply::Page(page) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            kinds: vec![K::Container as i32],
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("container page".into());
    };
    assert_eq!(page.total, 1);
    Ok(())
}

fn recreation_page(
    store: &Store,
    actor: &Context,
    workload: &wire::AssetRef,
) -> Result<api::ContainerRecreationPage, Error> {
    let Reply::ContainerRecreationPage(page) = store
        .workspace(
            actor,
            api::Request {
                command: Some(Command::ContainerRecreations(
                    api::ContainerRecreationQuery::default(),
                )),
                working: Some(api::WorkingContext {
                    roots: vec![workload.clone()],
                    ..Default::default()
                }),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)?
    else {
        return Err(Error::Corrupt);
    };
    Ok(page)
}

// Review of a single host must remain reachable even when other sources own
// more proposals than one globally inspected batch.
#[test]
fn compose_recreation_host_scope_precedes_page_limit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut hosts = Vec::new();
    for source in 0..5 {
        let mut initial = compose_report('a', 100);
        initial.source = format!("Source {source}");
        let first = accept(&store, &preview(&store, initial)?)?;
        let mut observed = compose_report('b', 200);
        let report = observed.report.as_mut().unwrap();
        let template = report.findings.split_off(4);
        for instance in 1..=32 {
            let id = format!("{instance:064x}");
            for mut finding in template.clone() {
                finding.key = finding.key.replace(&"b".repeat(64), &id);
                finding.parent = finding
                    .parent
                    .map(|value| value.replace(&"b".repeat(64), &id));
                for field in &mut finding.fields {
                    if field.name == "runtime_object_id" {
                        *field = text_field("runtime_object_id", &id);
                    }
                }
                report.findings.push(finding);
            }
        }
        refresh_compose(&store, &first.targets[0], observed)?;
        let page = recreation_page(&store, &operator(), &first.targets[4])?;
        assert_eq!(page.candidates.len(), 25);
        hosts.push((page.candidates[0].id.clone(), first.targets));
    }
    let (_, assets) = hosts
        .into_iter()
        .max_by(|a, b| a.0.cmp(&b.0))
        .ok_or("host")?;
    let host = assets[0].clone();
    let site = create(&store, &operator(), K::Site, "Selected site")?;
    call(
        &store,
        &operator(),
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(host.clone()),
                to: Some(site.clone()),
                kind: wire::RelationKind::InstalledIn as i32,
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?;
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        assets
            .iter()
            .map(AssetRef::try_from)
            .collect::<Result<Vec<_>, _>>()?,
    );
    restricted.grants.push(Grant {
        scope: Scope::Kinds(vec![K::Container]),
        read: Fields::All,
        write: Fields::All,
        writable: false,
    });
    let query = |actor: &Context, roots: Vec<wire::AssetRef>, cursor| {
        store.workspace(
            actor,
            api::Request {
                command: Some(Command::ContainerRecreations(
                    api::ContainerRecreationQuery {
                        cursor,
                        ..Default::default()
                    },
                )),
                working: Some(api::WorkingContext {
                    roots,
                    ..Default::default()
                }),
            },
            100,
        )
    };
    for (actor, roots) in [
        (&operator(), vec![host]),
        (&operator(), vec![site]),
        (&restricted, vec![]),
    ] {
        let Reply::ContainerRecreationPage(first) = query(actor, roots.clone(), None)?
            .result
            .ok_or(Error::Corrupt)?
        else {
            return Err("first page".into());
        };
        assert_eq!(first.candidates.len(), 25);
        let Reply::ContainerRecreationPage(second) = query(actor, roots, first.next)?
            .result
            .ok_or(Error::Corrupt)?
        else {
            return Err("second page".into());
        };
        assert_eq!(second.candidates.len(), 7);
        assert!(second.next.is_none());
    }
    Ok(())
}

// Removing an adopted instance must reclaim its exact source-local workload
// alias while retaining the other instance and its accepted workload identity.
#[cfg(feature = "diagnostics")]
#[test]
fn compose_instance_removal_reclaims_workload_alias() -> TestResult {
    use coordinode_core::graph::types::Value;
    for discovered in [false, true] {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
        let workload = &first.targets[4];
        let instance = if discovered {
            refresh_compose(&store, &first.targets[0], compose_report('b', 200))?;
            let page = recreation_page(&store, &operator(), workload)?;
            let Reply::Mutation(accepted) = store
                .workspace(
                    &operator(),
                    api::Request {
                        command: Some(Command::RecordContainer(api::ContainerRecording {
                            discovery_candidate: Some(page.candidates[0].id.clone()),
                            source: Some(workload.clone()),
                            workload: Some(workload.clone()),
                            ..Default::default()
                        })),
                        working: Some(api::WorkingContext {
                            roots: vec![workload.clone()],
                            expected: Some(page.revision),
                            ..Default::default()
                        }),
                    },
                    100,
                )?
                .result
                .ok_or(Error::Corrupt)?
            else {
                return Err("recording".into());
            };
            accepted.targets[0].clone()
        } else {
            let second = accept(&store, &preview(&store, compose_report('b', 200))?)?;
            assert_eq!(&second.targets[4], workload);
            second.targets[5].clone()
        };
        let mut observation = compose_report('b', 200);
        observation.report.as_mut().unwrap().observed_at = 300;
        refresh_compose(&store, &first.targets[0], observation)?;
        let workload_ref = AssetRef::try_from(workload)?;
        assert!(!store.asset(workload_ref)?.observed.is_empty());
        let mapping_count = || {
            store
                .diagnostic_database()
                .execute_cypher_shared(
                    "MATCH (n:OmRow {parent:$parent}) RETURN n.key AS key",
                    Some(std::collections::HashMap::from([(
                        "parent".into(),
                        Value::String(format!("asset/{}/host-mappings", workload.asset_id)),
                    )])),
                    None,
                    None,
                    None,
                )
                .map(|result| result.rows.len())
        };
        assert_eq!(mapping_count()?, 2);
        let Reply::Detail(detail) = call(
            &store,
            &operator(),
            Command::Read(api::Read {
                target: Some(instance.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err("instance detail".into());
        };
        for relation in detail.relations {
            call(
                &store,
                &operator(),
                Command::Relation(api::Relationship {
                    relation: Some(relation),
                    remove: true,
                }),
            )?;
        }
        call(
            &store,
            &operator(),
            Command::Bulk(api::Bulk {
                targets: vec![instance],
                expected: store.usage()?.revision,
                remove: true,
                ..Default::default()
            }),
        )?;
        assert_eq!(mapping_count()?, 1);
        assert!(store.asset(workload_ref)?.observed.is_empty());
    }
    Ok(())
}

// Detached former instances retain only their original mapping association.
#[cfg(feature = "diagnostics")]
#[test]
fn compose_instance_cleanup_preserves_rebound_workload_mapping() -> TestResult {
    use coordinode_core::graph::types::Value;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let former = &first.targets[4];
    let instance = &first.targets[5];
    for target in [instance, former] {
        let Reply::Detail(detail) = call(
            &store,
            &operator(),
            Command::Read(api::Read {
                target: Some(target.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err("asset detail".into());
        };
        for relation in detail.relations {
            call(
                &store,
                &operator(),
                Command::Relation(api::Relationship {
                    relation: Some(relation),
                    remove: true,
                }),
            )?;
        }
    }
    call(
        &store,
        &operator(),
        Command::Bulk(api::Bulk {
            targets: vec![former.clone()],
            expected: store.usage()?.revision,
            remove: true,
            ..Default::default()
        }),
    )?;
    let mut next = compose_report('a', 200);
    next.selection.pop();
    let rebound = accept(&store, &preview(&store, next)?)?;
    let workload = rebound.targets.last().ok_or("workload")?;
    assert_ne!(workload, former);
    let mappings = || {
        store
            .diagnostic_database()
            .execute_cypher_shared(
                "MATCH (n:OmRow {parent:$parent}) RETURN n.key AS key",
                Some(std::collections::HashMap::from([(
                    "parent".into(),
                    Value::String(format!("asset/{}/host-mappings", workload.asset_id)),
                )])),
                None,
                None,
                None,
            )
            .map(|result| result.rows.len())
    };
    assert_eq!(mappings()?, 1);
    call(
        &store,
        &operator(),
        Command::Bulk(api::Bulk {
            targets: vec![instance.clone()],
            expected: store.usage()?.revision,
            remove: true,
            ..Default::default()
        }),
    )?;
    assert_eq!(mappings()?, 1);
    Ok(())
}

// Restricted launch evidence cannot establish automatic workload continuity.
#[test]
fn compose_import_does_not_match_unreadable_directory() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut first = compose_report('a', 100);
    first.report.as_mut().unwrap().findings[4]
        .fields
        .push(text_field("working_directory", "/first"));
    accept(&store, &preview(&store, first)?)?;
    let mut second = compose_report('b', 200);
    second.report.as_mut().unwrap().findings[4]
        .fields
        .push(text_field("working_directory", "/second"));
    let mut actor = operator();
    actor.grants[0].scope = Scope::Kinds(vec![
        K::Device,
        K::SoftwareInstallation,
        K::Interface,
        K::Container,
    ]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::Workload]),
        read: Fields::Selected(
            [
                "name",
                "workload_kind",
                "compose_project",
                "compose_service",
                "relations",
                "identity_evidence",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ),
        write: Fields::All,
        writable: true,
    });
    let before = store.usage()?;
    assert!(matches!(
        call(&store, &actor, Command::HostImport(second)),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Hidden workload kind cannot establish a standalone name match.
#[test]
fn compose_review_excludes_hidden_workload_kind() -> TestResult {
    restricted_launch_evidence("workload_kind")
}

// Restricted, contradictory launch directory evidence cannot be treated as absent.
#[test]
fn compose_review_excludes_hidden_working_directory() -> TestResult {
    restricted_launch_evidence("working_directory")
}

fn restricted_launch_evidence(hidden: &str) -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut initial = compose_report('a', 100);
    initial.report.as_mut().unwrap().findings[4]
        .fields
        .push(text_field("working_directory", "/first"));
    let first = accept(&store, &preview(&store, initial)?)?;
    let rejected = &first.targets[4];
    let mut observation = compose_report('b', 200);
    let fields = &mut observation.report.as_mut().unwrap().findings[4].fields;
    if hidden == "workload_kind" {
        *fields = vec![
            text_field("name", "worker-a"),
            text_field("workload_kind", "WORKLOAD_KIND_STANDALONE"),
        ];
    } else {
        fields.push(text_field("working_directory", "/second"));
    }
    let Reply::Mutation(accepted) = call(
        &store,
        &operator(),
        Command::Write(api::Write {
            kind: K::Workload as i32,
            parent: Some(first.targets[3].clone()),
            changes: fields.clone(),
            ..Default::default()
        }),
    )?
    else {
        return Err("workload".into());
    };
    let allowed = &accepted.targets[0];
    refresh_compose(&store, &first.targets[0], observation)?;
    let mut actor = operator();
    actor.grants[0].scope = Scope::Kinds(vec![
        K::Device,
        K::SoftwareInstallation,
        K::Interface,
        K::Container,
    ]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::Workload]),
        read: Fields::Selected(
            [
                "name",
                "workload_kind",
                "compose_project",
                "compose_service",
                "working_directory",
                "relations",
                "identity_evidence",
            ]
            .into_iter()
            .filter(|name| *name != hidden)
            .map(str::to_owned)
            .collect(),
        ),
        write: Fields::All,
        writable: true,
    });
    actor.grants.push(Grant {
        scope: Scope::Targets(vec![AssetRef::try_from(allowed)?]),
        read: Fields::All,
        write: Fields::All,
        writable: true,
    });
    let page = recreation_page(&store, &operator(), allowed)?;
    let reference = page.candidates[0].id.clone();
    assert_eq!(
        recreation_page(&store, &actor, allowed)?.candidates.len(),
        1
    );
    assert!(
        recreation_page(&store, &actor, rejected)?
            .candidates
            .is_empty()
    );
    let Reply::ContainerRecreationPage(indicators) = store
        .workspace(
            &actor,
            api::Request {
                command: Some(Command::ContainerRecreations(
                    api::ContainerRecreationQuery {
                        indicators_only: true,
                        ..Default::default()
                    },
                )),
                working: Some(api::WorkingContext {
                    roots: vec![allowed.clone(), rejected.clone()],
                    ..Default::default()
                }),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)?
    else {
        return Err("indicators".into());
    };
    assert_eq!(indicators.indicated_workloads, vec![allowed.clone()]);
    let before = store.usage()?;
    let denied = store.workspace(
        &actor,
        api::Request {
            command: Some(Command::RecordContainer(api::ContainerRecording {
                discovery_candidate: Some(reference),
                source: Some(rejected.clone()),
                workload: Some(rejected.clone()),
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                roots: vec![rejected.clone()],
                expected: Some(before.revision),
                ..Default::default()
            }),
        },
        100,
    );
    assert!(matches!(denied, Err(Error::Rejected(error)) if matches!(*error, Error::Denied)));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Too many matching deployments cannot hide a separate, unambiguous proposal.
#[test]
fn compose_ambiguous_candidate_does_not_block_independent_review() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let runtime = &first.targets[3];
    for service in std::iter::repeat_n("worker", 8).chain(["other"]) {
        call(
            &store,
            &operator(),
            Command::Write(api::Write {
                kind: K::Workload as i32,
                parent: Some(runtime.clone()),
                changes: vec![
                    text_field("name", "Additional deployment"),
                    text_field("workload_kind", "WORKLOAD_KIND_COMPOSE"),
                    text_field("compose_project", "project"),
                    text_field("compose_service", service),
                ],
                ..Default::default()
            }),
        )?;
    }
    let mut report = compose_report('b', 200);
    let mut other = compose_report('c', 200)
        .report
        .unwrap()
        .findings
        .split_off(4);
    other[0]
        .fields
        .iter_mut()
        .find(|field| field.name == "compose_service")
        .unwrap()
        .value = Some(wire::field::Value::Text("other".into()));
    report.report.as_mut().unwrap().findings.extend(other);
    refresh_compose(&store, &first.targets[0], report)?;
    let page = recreation_page(&store, &operator(), runtime)?;
    assert_eq!(page.candidates.len(), 2);
    assert_eq!(
        page.candidates
            .iter()
            .filter(|candidate| candidate.associations.is_empty())
            .count(),
        1
    );
    assert_eq!(
        page.candidates
            .iter()
            .filter(|candidate| candidate.associations.len() == 1)
            .count(),
        1
    );
    Ok(())
}

// An extensive set of former replicas must not hide a matching deployment
// or prevent recording the current instance without changing former ones.
#[test]
fn compose_review_preserves_association_with_many_former_instances() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let workload = &first.targets[4];
    for index in 0..25 {
        let reply = store.workspace(
            &operator(),
            api::Request {
                command: Some(Command::RecordContainer(api::ContainerRecording {
                    source: Some(workload.clone()),
                    workload: Some(workload.clone()),
                    runtime: Some(first.targets[3].clone()),
                    fields: vec![text_field("name", &format!("Replica {index}"))],
                    ..Default::default()
                })),
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
            },
            100,
        )?;
        assert!(matches!(reply.result, Some(Reply::Mutation(_))));
    }
    refresh_compose(&store, &first.targets[0], compose_report('b', 200))?;
    let replicas = || -> Result<Vec<api::Item>, Error> {
        let Reply::Page(page) = call(
            &store,
            &operator(),
            Command::Query(api::Query {
                kinds: vec![K::Container as i32],
                columns: [
                    "name",
                    "lifecycle",
                    "runtime_object_id",
                    "runtime_lifetime",
                    "image_digest",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
                limit: 100,
                ..Default::default()
            }),
        )?
        else {
            return Err(Error::Corrupt);
        };
        Ok(page.items)
    };
    let before = replicas()?;
    assert_eq!(before.len(), 26);
    let page = recreation_page(&store, &operator(), workload)?;
    let candidate = &page.candidates[0];
    assert_eq!(candidate.associations.len(), 1);
    assert!(candidate.associations[0].former_instances.is_empty());
    assert!(candidate.dismiss_allowed);
    let result = store.workspace(
        &operator(),
        api::Request {
            command: Some(Command::RecordContainer(api::ContainerRecording {
                discovery_candidate: Some(candidate.id.clone()),
                source: Some(workload.clone()),
                workload: Some(workload.clone()),
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                roots: vec![workload.clone()],
                expected: Some(page.revision),
                ..Default::default()
            }),
        },
        100,
    )?;
    assert!(matches!(result.result, Some(Reply::Mutation(_))));
    let after = replicas()?;
    assert_eq!(after.len(), 27);
    for previous in before {
        assert_eq!(
            after.iter().find(|item| item.target == previous.target),
            Some(&previous)
        );
    }
    Ok(())
}

// A selected deployment remains reviewable after its runtime grows beyond
// the broad association budget. Other deployments cannot consume that bound.
#[test]
fn compose_review_selected_workload_precedes_runtime_bound() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let host = &first.targets[0];
    let runtime = &first.targets[3];
    let workload = &first.targets[4];
    refresh_compose(&store, host, compose_report('b', 200))?;
    for index in 0..128 {
        call(
            &store,
            &operator(),
            Command::Write(api::Write {
                kind: K::Workload as i32,
                parent: Some(runtime.clone()),
                changes: vec![text_field("name", &format!("Unrelated deployment {index}"))],
                ..Default::default()
            }),
        )?;
    }
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 1);
    assert_eq!(page.candidates[0].associations.len(), 1);
    assert_eq!(
        page.candidates[0].associations[0]
            .workload
            .as_ref()
            .and_then(|item| item.target.as_ref()),
        Some(workload)
    );
    // A new observation can still refresh the mapped source and retain its
    // contextual evidence when the broad association budget is exhausted.
    refresh_compose(&store, host, compose_report('c', 300))?;
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 1);
    assert_eq!(page.candidates[0].observed_at, 300);
    assert_eq!(page.candidates[0].associations.len(), 1);
    assert_eq!(
        page.candidates[0].associations[0]
            .workload
            .as_ref()
            .and_then(|item| item.target.as_ref()),
        Some(workload)
    );
    let result = store.workspace(
        &operator(),
        api::Request {
            command: Some(Command::RecordContainer(api::ContainerRecording {
                discovery_candidate: Some(page.candidates[0].id.clone()),
                source: Some(workload.clone()),
                workload: Some(workload.clone()),
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                roots: vec![workload.clone()],
                expected: Some(page.revision),
                ..Default::default()
            }),
        },
        100,
    )?;
    assert!(matches!(result.result, Some(Reply::Mutation(_))));
    Ok(())
}

// A caller that cannot review lifecycle cannot select a disposed former instance
// for retirement, even if they can write that field.
#[test]
fn compose_review_cannot_retire_unreadable_disposed_instance() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let old = &first.targets[5];
    let workload = &first.targets[4];
    let revision = store.asset(AssetRef::try_from(old)?)?.revision;
    call(
        &store,
        &operator(),
        Command::Write(api::Write {
            target: Some(old.clone()),
            kind: K::Container as i32,
            expected: Some(revision),
            changes: vec![text_field("lifecycle", "ASSET_LIFECYCLE_DISPOSED")],
            ..Default::default()
        }),
    )?;
    refresh_compose(&store, &first.targets[0], compose_report('b', 200))?;
    let mut actor = operator();
    actor.grants[0].scope = Scope::Kinds(vec![
        K::Device,
        K::SoftwareInstallation,
        K::Interface,
        K::Workload,
    ]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::Container]),
        read: Fields::Selected(
            [
                "name",
                "runtime_object_id",
                "runtime_lifetime",
                "image_digest",
                "relations",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ),
        write: Fields::All,
        writable: true,
    });
    let page = recreation_page(&store, &actor, workload)?;
    assert_eq!(page.candidates.len(), 1);
    assert!(
        page.candidates[0].associations[0]
            .former_instances
            .is_empty()
    );
    let before = store.usage()?;
    let result = store.workspace(
        &actor,
        api::Request {
            command: Some(Command::RecordContainer(api::ContainerRecording {
                discovery_candidate: Some(page.candidates[0].id.clone()),
                source: Some(old.clone()),
                workload: Some(workload.clone()),
                retire_old: true,
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                roots: vec![workload.clone()],
                expected: Some(page.revision),
                ..Default::default()
            }),
        },
        100,
    );
    assert!(matches!(result,Err(Error::Rejected(error)) if matches!(*error,Error::Conflict)));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A more restricted refresher cannot erase an earlier dismissal merely by
// failing to see the associated workload in the same complete source report.
#[test]
fn compose_restricted_refresh_preserves_dismissal() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let host = &first.targets[0];
    let workload = &first.targets[4];
    refresh_compose(&store, host, compose_report('b', 200))?;
    let page = recreation_page(&store, &operator(), workload)?;
    store.workspace(
        &operator(),
        api::Request {
            command: Some(Command::DismissContainerRecreation(
                api::DismissContainerRecreation {
                    candidate: page.candidates[0].id.clone(),
                },
            )),
            working: Some(api::WorkingContext {
                roots: vec![workload.clone()],
                expected: Some(page.revision),
                ..Default::default()
            }),
        },
        100,
    )?;
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(
        first.targets[..4]
            .iter()
            .map(AssetRef::try_from)
            .collect::<Result<Vec<_>, _>>()?,
    );
    let mut same = compose_report('b', 200);
    same.report.as_mut().unwrap().observed_at = 300;
    refresh_compose_as(&store, &restricted, host, same.clone(), 100)?;
    same.report.as_mut().unwrap().observed_at = 400;
    refresh_compose(&store, host, same.clone())?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    let report = same.report.as_mut().unwrap();
    report.observed_at = 500;
    report.findings.last_mut().unwrap().fields[0] = text_field("name", "Updated evidence");
    refresh_compose_as(&store, &restricted, host, same, 100)?;
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 1);
    assert!(
        page.candidates[0]
            .fields
            .contains(&text_field("name", "Updated evidence"))
    );
    Ok(())
}

// Discovery is a question until reviewed. Dismissal survives fresh equal
// observations, and a material change can be accepted without a new workload.
#[test]
fn compose_refresh_review_dismissal_and_atomic_acceptance() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let host = &first.targets[0];
    let workload = &first.targets[4];
    let before = store.usage()?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    assert_eq!(store.usage()?, before);
    refresh_compose(&store, host, compose_report('b', 200))?;
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 1);
    let candidate = &page.candidates[0];
    assert_eq!(
        candidate.associations[0]
            .workload
            .as_ref()
            .and_then(|item| item.target.as_ref()),
        Some(workload)
    );
    assert_eq!(
        candidate.associations[0].former_instances[0]
            .target
            .as_ref(),
        Some(&first.targets[5])
    );
    let Reply::Page(containers) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            kinds: vec![K::Container as i32],
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("containers".into());
    };
    assert_eq!(containers.total, 1);
    let working = api::WorkingContext {
        roots: vec![workload.clone()],
        expected: Some(page.revision),
        ..Default::default()
    };
    store.workspace(
        &operator(),
        api::Request {
            command: Some(Command::DismissContainerRecreation(
                api::DismissContainerRecreation {
                    candidate: candidate.id.clone(),
                },
            )),
            working: Some(working),
        },
        100,
    )?;
    let mut same = compose_report('b', 200);
    same.report.as_mut().unwrap().observed_at = 300;
    refresh_compose(&store, host, same.clone())?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    same.report.as_mut().unwrap().observed_at = 400;
    same.report
        .as_mut()
        .unwrap()
        .findings
        .last_mut()
        .unwrap()
        .fields[0] = text_field("name", "Worker updated");
    refresh_compose(&store, host, same)?;
    let page = recreation_page(&store, &operator(), workload)?;
    assert_eq!(page.candidates.len(), 1);
    let candidate = page.candidates[0].id.clone();
    let mut denied = operator();
    denied.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(workload)?]);
    assert!(
        recreation_page(&store, &denied, workload)?
            .candidates
            .is_empty()
    );
    let request = api::Request {
        command: Some(Command::RecordContainer(api::ContainerRecording {
            discovery_candidate: Some(candidate),
            source: Some(workload.clone()),
            workload: Some(workload.clone()),
            ..Default::default()
        })),
        working: Some(api::WorkingContext {
            roots: vec![workload.clone()],
            expected: Some(page.revision),
            ..Default::default()
        }),
    };
    let result = store.workspace(&operator(), request.clone(), 100)?;
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let after = store.usage()?;
    assert_eq!(store.workspace(&operator(), request.clone(), 100)?, result);
    assert_eq!(store.usage()?, after);
    let mut image = Vec::new();
    store.export(&mut image)?;
    let restored_dir = tempfile::tempdir()?;
    let restored = Store::restore(restored_dir.path(), &image, policy(), image.len() as u64)?;
    let restored_before = restored.usage()?;
    assert_eq!(restored.workspace(&operator(), request, 100)?, result);
    assert_eq!(restored.usage()?, restored_before);
    Ok(())
}

// Manual and discovery recording share an identity claim. A stale proposal
// cannot create a duplicate and a fresh review must select the existing asset.
#[test]
fn compose_review_reuses_manually_recorded_instance() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, compose_report('a', 100))?)?;
    let workload = &first.targets[4];
    refresh_compose(&store, &first.targets[0], compose_report('b', 200))?;
    let page = recreation_page(&store, &operator(), workload)?;
    let [candidate] = page.candidates.as_slice() else {
        return Err("discovery candidate".into());
    };
    let mut discovery = api::Request {
        command: Some(Command::RecordContainer(api::ContainerRecording {
            discovery_candidate: Some(candidate.id.clone()),
            source: Some(workload.clone()),
            workload: Some(workload.clone()),
            ..Default::default()
        })),
        working: Some(api::WorkingContext {
            roots: vec![workload.clone()],
            expected: Some(page.revision),
            ..Default::default()
        }),
    };
    let manual = store.workspace(
        &operator(),
        api::Request {
            command: Some(Command::RecordContainer(api::ContainerRecording {
                source: Some(workload.clone()),
                workload: Some(workload.clone()),
                runtime: candidate
                    .runtime
                    .as_ref()
                    .and_then(|item| item.target.clone()),
                fields: candidate.fields.clone(),
                ..Default::default()
            })),
            working: Some(api::WorkingContext {
                expected: Some(page.revision),
                ..Default::default()
            }),
        },
        100,
    )?;
    let Reply::Mutation(recorded) = manual.result.ok_or(Error::Corrupt)? else {
        return Err("manual recording".into());
    };
    assert!(matches!(
        store.workspace(&operator(), discovery.clone(), 100),
        Err(Error::Conflict)
    ));
    let page = recreation_page(&store, &operator(), workload)?;
    let [candidate] = page.candidates.as_slice() else {
        return Err("current candidate".into());
    };
    let existing = candidate
        .existing
        .as_ref()
        .and_then(|item| item.target.clone());
    assert_eq!(existing.as_ref(), recorded.targets.first());
    let Some(Command::RecordContainer(recording)) = discovery.command.as_mut() else {
        return Err("recording".into());
    };
    recording.existing = existing;
    discovery.working.as_mut().unwrap().expected = Some(page.revision);
    let Reply::Mutation(accepted) = store
        .workspace(&operator(), discovery, 100)?
        .result
        .ok_or(Error::Corrupt)?
    else {
        return Err("discovery recording".into());
    };
    assert_eq!(accepted.targets, recorded.targets);
    assert!(
        recreation_page(&store, &operator(), workload)?
            .candidates
            .is_empty()
    );
    Ok(())
}
// Unselected parent identity is not replaced with a fabricated OS/device.
#[test]
fn selection_cannot_invent_a_missing_parent() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    let mut request = draft();
    request.selection.remove(0);
    assert!(matches!(preview(&store, request), Err(Error::Invalid)));
    assert_eq!(before, store.usage()?);
    Ok(())
}
// Temporary addresses are refused at the store boundary even if a modified
// collector bypasses its own serialization filter.
#[test]
fn temporary_address_in_a_host_report_never_reaches_inventory() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    let mut request = draft();
    request.report.as_mut().unwrap().findings[2].addresses[0].stability =
        api::AddressStability::Temporary as i32;
    assert!(matches!(preview(&store, request), Err(Error::Invalid)));
    assert_eq!(before, store.usage()?);
    Ok(())
}
// Concurrent inventory edits invalidate the reviewed revision rather than
// accepting an old report against a different ancestry or field authority.
#[test]
fn host_preview_rechecks_the_commit_revision() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let proposed = preview(&store, draft())?;
    create(&store, &operator(), K::Device, "Concurrent host")?;
    assert!(
        matches!(accept(&store, &proposed), Err(Error::Rejected(error)) if matches!(*error, Error::Conflict))
    );
    Ok(())
}

// Every complete parent prefix is independently reviewable; validating a
// nested report cannot require committing its parents before the preview.
#[test]
fn each_selected_parent_prefix_can_be_previewed() -> TestResult {
    for count in 1..=3 {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        let mut request = draft();
        request.selection.truncate(count);
        let result = preview(&store, request);
        // This fixture contains synthetic inventory only, without provider
        // accounts or credentials; failure diagnostics retain the typed result.
        assert!(result.is_ok(), "selected parent prefix {count}: {result:?}");
    }
    Ok(())
}

// Equal address bytes in separate source scopes do not identify one device or
// create address assets. Both accepted interface incarnations remain distinct.
#[test]
fn equal_ip_on_different_hosts_does_not_merge_inventory() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, draft())?)?;
    let mut other = draft();
    other.report.as_mut().expect("report").source_basis = "c".repeat(64);
    let second = accept(&store, &preview(&store, other)?)?;
    assert_ne!(first.targets[2], second.targets[2]);
    let Reply::Page(page) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            kinds: vec![K::IpAddress as i32],
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("page".into());
    };
    assert_eq!(page.total, 0);
    Ok(())
}

// Dual boot shares explicitly matched hardware, never the OS interface or
// service namespace. Observing another installation cannot erase the first.
#[test]
fn another_os_can_match_hardware_without_reusing_its_interfaces() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let first = accept(&store, &preview(&store, draft())?)?;
    let mut second = draft();
    let report = second.report.as_mut().expect("report");
    report.platform = "windows".into();
    report.source_basis = "d".repeat(64);
    report.boot_basis = "e".repeat(64);
    second.selection[0].target = Some(first.targets[0].clone());
    let second = accept(&store, &preview(&store, second)?)?;
    assert_eq!(first.targets[0], second.targets[0]);
    assert_ne!(first.targets[1], second.targets[1]);
    assert_ne!(first.targets[2], second.targets[2]);
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(first.targets[2].clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    assert_eq!(
        detail.current_addresses[0].observations[0]
            .value
            .as_ref()
            .expect("current address")
            .address,
        "192.0.2.7"
    );
    Ok(())
}

// Running on an OS does not prove that its execution host is physical. Match
// an explicitly known VM without retyping it or inventing another Device.
#[test]
fn an_unclassified_execution_host_can_match_an_existing_vm() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let vm = create(&store, &operator(), K::VirtualMachine, "Known VM")?;
    let mut request = draft();
    request.report.as_mut().expect("report").findings[0].kind = K::Unspecified as i32;
    request.selection[0].target = Some(vm.clone());
    let accepted = accept(&store, &preview(&store, request)?)?;
    assert_eq!(accepted.targets[0], vm);
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(vm),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    assert_eq!(
        detail
            .item
            .as_ref()
            .expect("VM")
            .fields
            .iter()
            .find(|v| v.name == "name")
            .expect("name"),
        &text_field("name", "Known VM")
    );
    Ok(())
}

// An OS cannot classify its execution host. New adoption needs an explicit
// physical/VM choice, and a later source mapping cannot retype that choice.
#[test]
fn new_execution_host_requires_a_reviewed_kind() -> TestResult {
    for kind in [K::Device, K::VirtualMachine] {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        let mut request = draft();
        request.report.as_mut().expect("report").findings[0].kind = K::Unspecified as i32;
        let before = store.usage()?;
        assert!(matches!(
            preview(&store, request.clone()),
            Err(Error::HostClassificationRequired)
        ));
        assert_eq!(store.usage()?, before);
        request.selection[0].kind = Some(kind as i32);
        let accepted = accept(&store, &preview(&store, request.clone())?)?;
        let Reply::Detail(detail) = call(
            &store,
            &operator(),
            Command::Read(api::Read {
                target: Some(accepted.targets[0].clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err("detail".into());
        };
        assert_eq!(detail.item.expect("host").kind, kind as i32);
        request.selection[0].kind = Some(if kind == K::Device {
            K::VirtualMachine
        } else {
            K::Device
        } as i32);
        assert!(matches!(preview(&store, request), Err(Error::Conflict)));
    }
    Ok(())
}

// A read-only actor cannot use report review as a write privilege, and refusal
// cannot leave a partial tree, preview payload or mapping behind.
#[test]
fn host_preview_requires_write_authority() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut actor = operator();
    actor.grants[0].writable = false;
    let before = store.usage()?;
    assert!(matches!(
        call(&store, &actor, Command::HostImport(draft())),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A file cannot relabel a Device as the reserved OS installation to borrow
// SoftwareInstallation-only network permission. Refusal leaves no preview.
#[test]
fn network_import_rejects_a_forged_installation_kind() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    let report = request.report.as_mut().expect("report");
    report.findings = vec![api::HostFinding {
        key: "installation".into(),
        kind: K::Device as i32,
        fields: vec![text_field("name", "Forged installation")],
        ..Default::default()
    }];
    report.network = Some(api::HostNetwork {
        socket_coverage: "not collected".into(),
        route_coverage: "verified".into(),
        application_coverage: "not collected".into(),
        packet_filter_coverage: "not collected".into(),
        ..Default::default()
    });
    request.selection = vec![api::HostSelection {
        key: "installation".into(),
        ..Default::default()
    }];
    request.network_parts = vec![api::HostNetworkPart::Routes as i32];
    let mut actor = operator();
    actor.grants[0].write = Fields::Selected(vec!["name".into()]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::SoftwareInstallation]),
        read: Fields::All,
        write: Fields::Selected(vec!["network_evidence".into()]),
        writable: true,
    });
    let before = store.usage()?;
    let result = call(&store, &actor, Command::HostImport(request));
    assert!(
        matches!(result, Err(Error::Invalid)),
        "forged installation type must be rejected"
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Runtime references must name installations, not a Service on which the actor
// has no relation write grant. Report keys cannot override kind-scoped grants.
#[test]
fn runtime_import_rejects_a_service_as_the_runtime() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request.report.as_mut().expect("report").findings = vec![
        api::HostFinding {
            key: "runtime".into(),
            kind: K::Service as i32,
            fields: vec![text_field("name", "Forged runtime")],
            ..Default::default()
        },
        api::HostFinding {
            key: "workload".into(),
            kind: K::Workload as i32,
            fields: vec![text_field("name", "Selected workload")],
            runtime: Some("runtime".into()),
            ..Default::default()
        },
    ];
    request.selection = ["runtime", "workload"]
        .into_iter()
        .map(|key| api::HostSelection {
            key: key.into(),
            ..Default::default()
        })
        .collect();
    let mut actor = operator();
    actor.grants[0].write = Fields::Selected(vec!["name".into()]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::SoftwareInstallation, K::Workload]),
        read: Fields::All,
        write: Fields::Selected(vec!["relations".into()]),
        writable: true,
    });
    let before = store.usage()?;
    let result = call(&store, &actor, Command::HostImport(request));
    assert!(
        matches!(result, Err(Error::Invalid)),
        "service cannot be an installation runtime"
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Reading a report does not opt the installation into route or policy storage.
// Explicit route selection accepts on-link rows without inventing a next hop.
#[test]
fn report_network_sections_require_explicit_selection() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request.report.as_mut().expect("report").network = Some(api::HostNetwork {
        observed_at: 100,
        basis: "b".repeat(64),
        source: "native".into(),
        socket_coverage: "not collected".into(),
        route_coverage: "verified".into(),
        application_coverage: "not collected".into(),
        packet_filter_coverage: "blocked".into(),
        routes: vec![api::LocalRoute {
            destination: "192.0.2.0/24".into(),
            interface: "en0".into(),
            family: "IPv4".into(),
            ..Default::default()
        }],
        routes_complete: true,
        ..Default::default()
    });
    let first = accept(&store, &preview(&store, request.clone())?)?;
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(first.targets[1].clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    assert!(detail.host_network.is_empty());
    request
        .network_parts
        .push(api::HostNetworkPart::Routes as i32);
    accept(&store, &preview(&store, request)?)?;
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(first.targets[1].clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    assert_eq!(detail.host_network[0].observations.len(), 1);
    let Some(api::network_observation::Value::Route(route)) =
        &detail.host_network[0].observations[0].value
    else {
        return Err("route".into());
    };
    assert!(route.gateway.is_empty());
    assert_eq!(route.interface, "en0");
    let mut policy_request = draft();
    policy_request.report.as_mut().expect("report").network = Some(api::HostNetwork {
        observed_at: 100,
        basis: "b".repeat(64),
        source: "native".into(),
        socket_coverage: "not collected".into(),
        route_coverage: "verified".into(),
        application_coverage: "verified".into(),
        packet_filter_coverage: "blocked".into(),
        firewall_enabled: Some(true),
        ..Default::default()
    });
    policy_request
        .network_parts
        .push(api::HostNetworkPart::ApplicationFirewall as i32);
    // Selecting another section of the same instant is not a contradictory
    // observation and cannot require collecting a new report just to import it.
    accept(&store, &preview(&store, policy_request)?)?;
    Ok(())
}

// Explicit removal retires source continuity too. A later reviewed adoption
// creates a new incarnation instead of following a dangling map to a removed one.
#[test]
fn removing_an_imported_resource_retires_its_source_mapping() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request.selection.truncate(1);
    let first = accept(&store, &preview(&store, request.clone())?)?;
    call(
        &store,
        &operator(),
        Command::Bulk(api::Bulk {
            targets: first.targets.clone(),
            expected: store.usage()?.revision,
            remove: true,
            changes: Vec::new(),
            ..Default::default()
        }),
    )?;
    let second = accept(&store, &preview(&store, request)?)?;
    assert_ne!(first.targets, second.targets);
    Ok(())
}

// Generic accepted fields need the same source fence as address/route facts.
// Selecting only hardware must not bypass stale or mixed-boot rejection.
#[test]
fn host_mapping_rejects_older_and_conflicting_same_instant_reports() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut current = draft();
    current.selection.truncate(1);
    current.report.as_mut().expect("report").observed_at = 200;
    accept(&store, &preview(&store, current.clone())?)?;
    let before = store.usage()?;
    let mut stale = current.clone();
    stale.report.as_mut().expect("report").observed_at = 100;
    stale.report.as_mut().expect("report").findings[0].fields[0] = text_field("name", "Stale name");
    assert!(matches!(preview(&store, stale), Err(Error::Conflict)));
    let mut mixed = current;
    mixed.report.as_mut().expect("report").boot_basis = "f".repeat(64);
    assert!(matches!(preview(&store, mixed), Err(Error::Conflict)));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// An already accepted proposal is not a standing override of later local intent.
// Replaying that file after a local edit must remain a no-op, not restore its name.
#[test]
fn identical_report_replay_does_not_undo_later_local_edits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut request = draft();
    request.selection.truncate(1);
    let accepted = accept(&store, &preview(&store, request.clone())?)?;
    let target = accepted.targets[0].clone();
    call(
        &store,
        &operator(),
        Command::Write(api::Write {
            target: Some(target),
            expected: Some(1),
            kind: K::Device as i32,
            changes: vec![text_field("name", "Local accepted name")],
            ..Default::default()
        }),
    )?;
    let before = store.usage()?;
    assert!(matches!(
        call(&store, &operator(), Command::HostImport(request))?,
        Reply::Mutation(_)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}
