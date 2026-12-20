use super::*;
use api::{reply::Result as Reply, request::Command};
use omloom_store::Class;
use wire::RelationKind as R;

// Software labels are inventory facts. A generic version policy must not become
// a built-in field with parsing or precedence semantics for every product.
#[test]
fn release_labels_have_no_universal_version_scheme() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    assert!(matches!(
        write(
            &store,
            None,
            K::SoftwareRelease,
            &[
                ("name", "Runtime basis"),
                ("version", "1.2.3"),
                ("version_scheme", "VERSION_SCHEME_SEMVER"),
            ],
        ),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A service implementation is only an execution context. Its interface remains
// usable without identifying a package/release or fabricating a remote tunnel end.
#[test]
fn network_context_does_not_require_a_software_catalog() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let os = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Local OS"),
            ("installation_kind", "INSTALLATION_KIND_OPERATING_SYSTEM"),
        ],
    )?;
    let service = create(&store, &operator(), K::Service, "Network runtime")?;
    let interface = create(&store, &operator(), K::Interface, "Local tunnel interface")?;
    link(&store, &os, &service, R::Contains)?;
    link(&store, &service, &interface, R::Contains)?;
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    let Reply::Page(page) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            view: api::View::Network as i32,
            roots: vec![service.clone()],
            level_only: true,
            columns: vec!["name".into()],
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("page".into());
    };
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].target.as_ref(), Some(&interface));
    assert!(
        store
            .asset(AssetRef::try_from(&os)?)?
            .intended
            .iter()
            .filter_map(|v| v.field.as_ref())
            .all(|f| f.name != "version")
    );
    let Reply::Page(catalog) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            view: api::View::Services as i32,
            kinds: vec![K::SoftwareProduct as i32, K::SoftwareRelease as i32],
            columns: vec!["name".into()],
            limit: 25,
            ..Default::default()
        }),
    )?
    else {
        return Err("catalog page".into());
    };
    assert!(catalog.items.is_empty());
    assert_eq!(store.usage()?, before);
    Ok(())
}

fn write(
    store: &Store,
    target: Option<&wire::AssetRef>,
    kind: K,
    values: &[(&str, &str)],
) -> Result<wire::AssetRef, Error> {
    let expected = target
        .map(|target| {
            store
                .asset(AssetRef::try_from(target).map_err(|_| Error::Invalid)?)
                .map(|a| a.revision)
        })
        .transpose()?;
    let Reply::Mutation(mutation) = call(
        store,
        &operator(),
        Command::Write(api::Write {
            target: target.cloned(),
            expected,
            kind: kind as i32,
            changes: values
                .iter()
                .map(|(name, value)| text_field(name, value))
                .collect(),
            ..Default::default()
        }),
    )?
    else {
        return Err(Error::Corrupt);
    };
    mutation.targets.into_iter().next().ok_or(Error::Corrupt)
}
fn link(store: &Store, from: &wire::AssetRef, to: &wire::AssetRef, kind: R) -> Result<(), Error> {
    call(
        store,
        &operator(),
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(from.clone()),
                to: Some(to.clone()),
                kind: kind as i32,
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?;
    Ok(())
}
// Vendor version labels are opaque current metadata. Reading or repeating them
// neither interprets precedence nor adds an application history or journal sync.
#[test]
fn release_labels_are_opaque_current_facts() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let target = write(
        &store,
        None,
        K::SoftwareRelease,
        &[
            ("name", "Router runtime basis"),
            ("version", "Vendor train 1.2 (LTS) / build 7"),
        ],
    )?;
    store.diagnostic_database().persist()?;
    let before = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    for _ in 0..10 {
        let asset = store.asset(AssetRef::try_from(&target)?)?;
        assert!(
            asset
                .intended
                .iter()
                .filter_map(|v| v.field.as_ref())
                .any(|f| f == &text_field("version", "Vendor train 1.2 (LTS) / build 7"))
        );
        write(
            &store,
            Some(&target),
            K::SoftwareRelease,
            &[("version", "Vendor train 1.2 (LTS) / build 7")],
        )?;
    }
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    assert_eq!(store.usage()?, before);
    Ok(())
}

// An installation updates its release binding without becoming new hardware or
// mutating a reusable release already referenced by another installation.
#[test]
fn installations_keep_hardware_identity_and_current_release_after_restart() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let hardware = create(&store, &operator(), K::Device, "Dual boot workstation")?;
    let windows = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Windows"),
            ("installation_kind", "INSTALLATION_KIND_OPERATING_SYSTEM"),
        ],
    )?;
    let linux = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Linux"),
            ("installation_kind", "INSTALLATION_KIND_OPERATING_SYSTEM"),
        ],
    )?;
    link(&store, &hardware, &windows, R::Contains)?;
    link(&store, &hardware, &linux, R::Contains)?;
    let release = write(
        &store,
        None,
        K::SoftwareRelease,
        &[("name", "Linux release"), ("version", "6.12")],
    )?;
    link(&store, &linux, &release, R::InstalledRelease)?;
    assert!(matches!(
        write(
            &store,
            Some(&release),
            K::SoftwareRelease,
            &[("version", "6.13")]
        ),
        Err(Error::Conflict)
    ));
    let before = store.usage()?;
    write(
        &store,
        Some(&release),
        K::SoftwareRelease,
        &[("version", "6.12")],
    )?;
    assert_eq!(store.usage()?, before);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert_eq!(
        store.asset(AssetRef::try_from(&hardware)?)?.kind,
        K::Device as i32
    );
    assert_eq!(
        store.asset(AssetRef::try_from(&windows)?)?.kind,
        K::SoftwareInstallation as i32
    );
    assert_eq!(
        store.asset(AssetRef::try_from(&linux)?)?.kind,
        K::SoftwareInstallation as i32
    );
    Ok(())
}

// Compose names and container IDs are facts within runtime contexts, never
// cross-daemon identity. Launch details may remain unknown and cannot hold env/argv.
#[test]
fn workload_facts_are_typed_and_container_lifetimes_do_not_mutate() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let workload = write(
        &store,
        None,
        K::Workload,
        &[
            ("name", "Research"),
            ("workload_kind", "WORKLOAD_KIND_COMPOSE"),
            ("compose_project", "research"),
            (
                "compose_files",
                "/project/compose.yml\n/project/overrides.yml",
            ),
        ],
    )?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Docker"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    link(&store, &workload, &runtime, R::RunsOn)?;
    let container = write(
        &store,
        None,
        K::Container,
        &[
            ("name", "worker"),
            ("runtime_object_id", "native-id"),
            ("runtime_lifetime", "creation-evidence"),
        ],
    )?;
    link(&store, &workload, &container, R::Contains)?;
    link(&store, &container, &runtime, R::RunsOn)?;
    let before = store.usage()?;
    assert!(matches!(
        write(
            &store,
            Some(&container),
            K::Container,
            &[("runtime_object_id", "replacement")]
        ),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        write(
            &store,
            Some(&workload),
            K::Workload,
            &[("environment", "TOKEN=secret")]
        ),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        write(
            &store,
            Some(&workload),
            K::Workload,
            &[("repository_reference", "https://token@example.test/repo")]
        ),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A CSV preview validates bounded labels before creating inventory.
// Accepted raw labels and source qualification survive restart and field redaction.
#[test]
fn software_csv_review_preserves_raw_values_and_field_boundaries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mappings: Vec<_> = ["name", "version", "raw_version", "normalization_basis"]
        .into_iter()
        .map(|name| api::Mapping {
            source: name.into(),
            field: name.into(),
        })
        .collect();
    let import = |version: &str| {
        Command::Import(api::Import {
            source: "operator-reviewed".into(),
            kind: K::SoftwareRelease as i32,
            csv: format!(
                "external_id,name,version,raw_version,normalization_basis\nr1,Reviewed release,{version},Vendor release 1.2,Publisher mapping revision 3\n"
            ),
            mappings: mappings.clone(),
            ..Default::default()
        })
    };
    let before = store.usage()?;
    let Reply::Preview(invalid) = call(&store, &operator(), import("Vendor\u{0001}label"))? else {
        return Err("preview".into());
    };
    assert!(invalid.id.is_none());
    assert!(invalid.rows[0].change.is_none());
    assert_eq!(store.usage()?, before);
    let Reply::Preview(preview) = call(&store, &operator(), import("Vendor train 1.2 (LTS)"))?
    else {
        return Err("preview".into());
    };
    assert!(preview.id.is_some());
    let Reply::Mutation(accepted) = call(
        &store,
        &operator(),
        Command::Import(api::Import {
            preview: preview.id,
            ..Default::default()
        }),
    )?
    else {
        return Err("mutation".into());
    };
    let target = accepted.targets[0].clone();
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let mut limited = operator();
    limited.grants[0].read = Fields::Selected(vec!["name".into(), "version".into()]);
    limited.grants[0].write = Fields::Selected(vec!["name".into()]);
    let Reply::Detail(detail) = call(
        &store,
        &limited,
        Command::Read(api::Read {
            target: Some(target.clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    assert!(
        detail
            .item
            .ok_or("item")?
            .fields
            .iter()
            .all(|f| matches!(f.name.as_str(), "name" | "version"))
    );
    assert!(matches!(
        call(
            &store,
            &limited,
            Command::Write(api::Write {
                target: Some(target.clone()),
                expected: Some(1),
                kind: K::SoftwareRelease as i32,
                changes: vec![text_field("raw_version", "erase")],
                ..Default::default()
            })
        ),
        Err(Error::Denied)
    ));
    let asset = store.asset(AssetRef::try_from(&target)?)?;
    assert!(
        asset
            .intended
            .iter()
            .filter_map(|v| v.field.as_ref())
            .any(|f| f == &text_field("raw_version", "Vendor release 1.2"))
    );
    Ok(())
}

// Runtime hosting cannot become a responsibility parent, whereas the selected
// workload's owned container can inherit. Creator attribution never inherits.
#[test]
fn runtime_and_catalog_links_never_transfer_responsibility() -> TestResult {
    use api::{AssignmentMode as M, ResponsibilityAction as A, ResponsibilityFacet as F};
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = create(
        &store,
        &operator(),
        K::SoftwareInstallation,
        "Shared runtime",
    )?;
    let workload = create(&store, &operator(), K::Workload, "Team workload")?;
    let container = create(&store, &operator(), K::Container, "Current container")?;
    link(&store, &workload, &runtime, R::RunsOn)?;
    link(&store, &workload, &container, R::Contains)?;
    let party = |subject: &str| api::PartyRef {
        issuer: "company.example".into(),
        subject: subject.into(),
        name: subject.into(),
        kind: api::PartyKind::Team as i32,
    };
    let assign = |target: &wire::AssetRef,
                  changes: Vec<api::ResponsibilityAssignment>|
     -> Result<(), Error> {
        store.workspace(
            &operator(),
            api::Request {
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
                command: Some(Command::Responsibility(api::Responsibility {
                    target: Some(target.clone()),
                    expected: Some(
                        store
                            .asset(AssetRef::try_from(target).map_err(|_| Error::Invalid)?)?
                            .revision,
                    ),
                    action: A::Apply as i32,
                    changes,
                    ..Default::default()
                })),
            },
            100,
        )?;
        Ok(())
    };
    assign(
        &runtime,
        vec![api::ResponsibilityAssignment {
            facet: F::ClaimedOwner as i32,
            mode: M::Explicit as i32,
            party: Some(party("operators")),
            ..Default::default()
        }],
    )?;
    assign(
        &workload,
        vec![
            api::ResponsibilityAssignment {
                facet: F::ClaimedOwner as i32,
                mode: M::Explicit as i32,
                party: Some(party("developers")),
                ..Default::default()
            },
            api::ResponsibilityAssignment {
                facet: F::Creator as i32,
                mode: M::Explicit as i32,
                party: Some(party("creator")),
                ..Default::default()
            },
        ],
    )?;
    assign(
        &container,
        vec![api::ResponsibilityAssignment {
            facet: F::ClaimedOwner as i32,
            mode: M::Inherit as i32,
            ..Default::default()
        }],
    )?;
    let Reply::Responsibility(state) = call(
        &store,
        &operator(),
        Command::Responsibility(api::Responsibility {
            target: Some(container),
            action: A::Read as i32,
            ..Default::default()
        }),
    )?
    else {
        return Err("responsibility".into());
    };
    let owner = state
        .effective
        .iter()
        .find(|r| r.facet == F::ClaimedOwner as i32)
        .ok_or("owner")?;
    assert_eq!(owner.party.as_ref().ok_or("party")?.subject, "developers");
    let creator = state
        .effective
        .iter()
        .find(|r| r.facet == F::Creator as i32)
        .ok_or("creator")?;
    assert!(creator.party.is_none());
    Ok(())
}

// Removing a referenced release's product binding must not allow the same
// release identity to be repurposed under another product in a later request.
#[test]
fn referenced_release_cannot_drop_its_product_qualification() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let product = create(&store, &operator(), K::SoftwareProduct, "Product")?;
    let release = create(&store, &operator(), K::SoftwareRelease, "Release")?;
    let installation = create(&store, &operator(), K::SoftwareInstallation, "Installed")?;
    link(&store, &release, &product, R::ReleaseOf)?;
    link(&store, &installation, &release, R::InstalledRelease)?;
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(release),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    let relation = detail
        .relations
        .into_iter()
        .find(|r| r.kind == R::ReleaseOf as i32)
        .ok_or("product relation")?;
    let before = store.usage()?;
    assert!(matches!(
        call(
            &store,
            &operator(),
            Command::Relation(api::Relationship {
                relation: Some(relation),
                remove: true
            })
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Unlinking a runtime is not permission to relabel a container lifetime as
// belonging to another daemon, or to adopt the same qualified lifetime twice.
#[test]
fn container_runtime_identity_survives_unlinking() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime_a = create(&store, &operator(), K::SoftwareInstallation, "Runtime A")?;
    let runtime_b = create(&store, &operator(), K::SoftwareInstallation, "Runtime B")?;
    let values = [
        ("name", "worker"),
        ("runtime_object_id", "id"),
        ("runtime_lifetime", "created"),
    ];
    let container = write(&store, None, K::Container, &values)?;
    link(&store, &container, &runtime_a, R::RunsOn)?;
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(container.clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    let relation = detail
        .relations
        .into_iter()
        .find(|r| r.kind == R::RunsOn as i32)
        .ok_or("runtime")?;
    call(
        &store,
        &operator(),
        Command::Relation(api::Relationship {
            relation: Some(relation),
            remove: true,
        }),
    )?;
    assert!(matches!(
        link(&store, &container, &runtime_b, R::RunsOn),
        Err(Error::Conflict)
    ));
    let other_daemon = write(&store, None, K::Container, &values)?;
    link(&store, &other_daemon, &runtime_b, R::RunsOn)?;
    let duplicate = write(&store, None, K::Container, &values)?;
    assert!(matches!(
        link(&store, &duplicate, &runtime_a, R::RunsOn),
        Err(Error::Conflict)
    ));
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert!(matches!(
        link(&store, &container, &runtime_b, R::RunsOn),
        Err(Error::Conflict)
    ));
    let mut image = Vec::new();
    store.export(&mut image)?;
    let restored_dir = tempfile::tempdir()?;
    let restored = Store::restore(restored_dir.path(), &image, policy(), 8 * 1_048_576)?;
    assert!(matches!(
        link(&restored, &container, &runtime_b, R::RunsOn),
        Err(Error::Conflict)
    ));
    // Removing the inventory object reclaims its current identity records.
    call(
        &store,
        &operator(),
        Command::Bulk(api::Bulk {
            targets: vec![container],
            expected: store.usage()?.revision,
            remove: true,
            ..Default::default()
        }),
    )?;
    link(&store, &duplicate, &runtime_a, R::RunsOn)?;
    Ok(())
}

// The host-facing full-record path must enforce the same lifetime invariant as
// the field editor, even when a replacement omits an existing identity field.
#[test]
fn full_record_replacement_cannot_erase_container_lifetime() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let target = write(
        &store,
        None,
        K::Container,
        &[
            ("name", "worker"),
            ("runtime_object_id", "id"),
            ("runtime_lifetime", "created"),
        ],
    )?;
    let mut asset = store.asset(AssetRef::try_from(&target)?)?;
    let revision = asset.revision;
    asset.intended.retain(|f| {
        f.field
            .as_ref()
            .is_none_or(|v| v.name != "runtime_lifetime")
    });
    let before = store.usage()?;
    assert!(matches!(
        store.save_asset(
            &admit(wire::record::Body::Asset(asset)),
            Some(revision),
            "fixture",
            100
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Resolving an unknown release fact is allowed; replacing an already asserted
// version is a new release, not a mutation of every installation using it.
#[test]
fn referenced_release_allows_filling_unknown_version() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let release = create(
        &store,
        &operator(),
        K::SoftwareRelease,
        "Not yet identified",
    )?;
    let installation = create(&store, &operator(), K::SoftwareInstallation, "Installed")?;
    link(&store, &installation, &release, R::InstalledRelease)?;
    write(
        &store,
        Some(&release),
        K::SoftwareRelease,
        &[("version", "Vendor build 1")],
    )?;
    assert!(matches!(
        write(
            &store,
            Some(&release),
            K::SoftwareRelease,
            &[("version", "Vendor build 2")]
        ),
        Err(Error::Conflict)
    ));
    Ok(())
}

// An upgrade replaces the current release edge, preserving both the installation
// and the old release still used elsewhere. A stale upgrade cannot overwrite it.
#[test]
fn upgrade_rebinds_one_installation_without_rewriting_other_consumers() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let a = create(
        &store,
        &operator(),
        K::SoftwareInstallation,
        "Installation A",
    )?;
    let b = create(
        &store,
        &operator(),
        K::SoftwareInstallation,
        "Installation B",
    )?;
    let old = create(&store, &operator(), K::SoftwareRelease, "Original release")?;
    let new = create(&store, &operator(), K::SoftwareRelease, "Updated release")?;
    link(&store, &a, &old, R::InstalledRelease)?;
    link(&store, &b, &old, R::InstalledRelease)?;
    let read = |target: &wire::AssetRef| -> Result<wire::Relation, Error> {
        let Reply::Detail(detail) = call(
            &store,
            &operator(),
            Command::Read(api::Read {
                target: Some(target.clone()),
                ..Default::default()
            }),
        )?
        else {
            return Err(Error::Corrupt);
        };
        detail
            .relations
            .into_iter()
            .find(|r| r.kind == R::InstalledRelease as i32)
            .ok_or(Error::Corrupt)
    };
    let mut change = read(&a)?;
    change.to = Some(new.clone());
    call(
        &store,
        &operator(),
        Command::Relation(api::Relationship {
            relation: Some(change.clone()),
            ..Default::default()
        }),
    )?;
    assert_eq!(read(&a)?.to, Some(new));
    assert_eq!(read(&b)?.to, Some(old));
    assert!(matches!(
        call(
            &store,
            &operator(),
            Command::Relation(api::Relationship {
                relation: Some(change),
                ..Default::default()
            })
        ),
        Err(Error::Conflict)
    ));
    Ok(())
}

// Concurrent admission of one fully qualified runtime lifetime has one winner.
// The database transaction protects the claim, independently of process locks.
#[test]
fn concurrent_container_identity_admission_has_one_winner() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = create(&store, &operator(), K::SoftwareInstallation, "Runtime")?;
    let values = [
        ("name", "worker"),
        ("runtime_object_id", "id"),
        ("runtime_lifetime", "created"),
    ];
    let first = write(&store, None, K::Container, &values)?;
    let second = write(&store, None, K::Container, &values)?;
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            barrier.wait();
            link(&store, &first, &runtime, R::RunsOn)
        });
        let b = scope.spawn(|| {
            barrier.wait();
            link(&store, &second, &runtime, R::RunsOn)
        });
        (a.join(), b.join())
    });
    let results = [
        results.0.map_err(|_| "thread failed")?,
        results.1.map_err(|_| "thread failed")?,
    ];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(
        results
            .iter()
            .filter(|r| r.is_err())
            .all(|r| matches!(r, Err(Error::Conflict)))
    );
    Ok(())
}

fn record_command(
    store: &Store,
    context: &Context,
    request: api::ContainerRecording,
    revision: u64,
) -> Result<Reply, Error> {
    store
        .workspace(
            context,
            api::Request {
                command: Some(Command::RecordContainer(request)),
                working: Some(api::WorkingContext {
                    expected: Some(revision),
                    ..Default::default()
                }),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)
}

// A rejected retry must settle the original attempt even when no other
// inventory change advances its admission revision.
#[test]
fn contextual_container_recording_recovers_lost_rejection() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Deployment")?;
    let mut request = api::ContainerRecording {
        source: Some(workload.clone()),
        workload: Some(workload),
        runtime: Some(runtime),
        fields: vec![
            text_field("name", "Worker"),
            text_field("image_digest", &format!("sha256:{}", "a".repeat(64))),
        ],
        ..Default::default()
    };
    let mut restricted = operator();
    restricted.grants[0].write = Fields::Selected(vec!["name".into(), "relations".into()]);
    let base = store.usage()?;
    assert!(
        matches!(record_command(&store, &restricted, request.clone(), base.revision), Err(Error::Rejected(cause)) if matches!(*cause, Error::Denied))
    );
    assert_eq!(store.usage()?, base);
    request.recover_rejection = true;
    let mut viewer = operator();
    viewer.grants[0].writable = false;
    assert!(matches!(
        record_command(&store, &viewer, request.clone(), base.revision),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, base);
    assert!(matches!(
        record_command(&store, &restricted, request.clone(), base.revision),
        Err(Error::AttemptNotCommitted(Some(cause))) if matches!(*cause, Error::Denied)
    ));
    let fenced = store.usage()?;
    assert_eq!(fenced.revision, base.revision + 1);
    let detail = Class::Detail as usize;
    let mut expected_rows = base.rows;
    expected_rows[detail] += 1;
    assert_eq!(fenced.rows, expected_rows);
    let mut expected_bytes = base.bytes;
    expected_bytes[detail] = fenced.bytes[detail];
    assert_eq!(fenced.bytes, expected_bytes);
    assert!(fenced.bytes[detail] > base.bytes[detail]);
    // Even an operator who can admit the original payload cannot submit it at
    // the fenced revision. A corrected draft uses the current revision.
    request.recover_rejection = false;
    assert!(matches!(
        record_command(&store, &operator(), request.clone(), base.revision),
        Err(Error::AttemptNotCommitted(Some(cause))) if matches!(*cause, Error::Denied)
    ));
    let rejected = request.clone();
    request.fields.pop();
    let result = record_command(&store, &restricted, request.clone(), base.revision + 1)?;
    assert!(matches!(result, Reply::Mutation(_)));
    // An intervening accepted write must not erase the known rejection.
    let before_replay = store.usage()?;
    assert!(
        matches!(record_command(&store, &restricted, rejected.clone(), base.revision), Err(Error::AttemptNotCommitted(Some(cause))) if matches!(*cause, Error::Denied))
    );
    let mut other_actor = restricted.clone();
    other_actor.actor = "other-operator".into();
    assert!(matches!(
        record_command(&store, &other_actor, rejected.clone(), base.revision),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    assert_eq!(store.usage()?, before_replay);
    // Losing the selected runtime's grant must not prevent abandonment by
    // somebody who still has relationship authority over the workload.
    restricted.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(
        request.workload.as_ref().ok_or("workload")?,
    )?]);
    request.recover_rejection = true;
    let before = store.usage()?;
    assert!(
        matches!(record_command(&store, &restricted, request, before.revision), Err(Error::AttemptNotCommitted(Some(cause))) if matches!(*cause, Error::Denied))
    );
    let after = store.usage()?;
    assert_eq!(after.revision, before.revision + 1);
    let mut expected_rows = before.rows;
    expected_rows[detail] += 1;
    assert_eq!(after.rows, expected_rows);
    let mut cursor = None;
    loop {
        let report = store.cleanup(2000, cursor.as_deref())?;
        cursor = report.cursor;
        if cursor.is_none() {
            break;
        }
    }
    let cleaned = store.usage()?;
    assert!(cleaned.rows[detail] < after.rows[detail]);
    assert!(matches!(
        record_command(&store, &operator(), rejected, base.revision),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    assert_eq!(store.usage()?, cleaned);
    Ok(())
}

// Exhausting optional outcome detail must not prevent a revision fence.
#[test]
fn contextual_container_recording_recovers_at_detail_limit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut ceiling = policy();
    ceiling.classes[Class::Detail as usize].rows = 2;
    let store = Store::open(dir.path(), ceiling)?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Deployment")?;
    let mut request = api::ContainerRecording {
        source: Some(workload.clone()),
        workload: Some(workload),
        runtime: Some(runtime),
        fields: vec![text_field("name", "Worker")],
        retire_old: true,
        recover_rejection: true,
        ..Default::default()
    };
    let base = store.usage()?;
    assert_eq!(base.rows[Class::Detail as usize], 2);
    assert!(
        matches!(record_command(&store, &operator(), request.clone(), base.revision), Err(Error::AttemptNotCommitted(Some(cause))) if matches!(*cause, Error::Denied))
    );
    let fenced = store.usage()?;
    assert_eq!(fenced.rows, base.rows);
    assert_eq!(fenced.bytes, base.bytes);
    assert_eq!(fenced.revision, base.revision + 1);
    request.recover_rejection = false;
    assert!(matches!(
        record_command(&store, &operator(), request, base.revision),
        Err(Error::AttemptNotCommitted(None))
    ));
    Ok(())
}

// The workload inferred by preparation is also the authority for settling a
// rejected submission that omitted its explicit workload selection.
#[test]
fn contextual_container_recording_closes_rejection_from_source() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Deployment")?;
    let request = api::ContainerRecording {
        source: Some(workload.clone()),
        runtime: Some(runtime),
        fields: vec![text_field("name", "Worker")],
        recover_rejection: true,
        ..Default::default()
    };
    let base = store.usage()?;
    assert!(
        matches!(record_command(&store, &operator(), request.clone(), base.revision), Err(Error::AttemptNotCommitted(Some(cause))) if matches!(*cause, Error::Invalid | Error::Conflict))
    );
    assert_eq!(store.usage()?.revision, base.revision + 1);
    let unrelated = create(&store, &operator(), K::Workload, "Unrelated")?;
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&unrelated)?]);
    let attempt = api::ContainerRecording {
        workload: Some(unrelated),
        ..request
    };
    let before = store.usage()?;
    assert!(matches!(
        record_command(&store, &restricted, attempt, before.revision),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Recreating an instance preserves its workload, never copies children, and
// replays the same outcome after unrelated edits, reopen and restore.
#[test]
fn contextual_container_recording_recovers_atomic_result() -> TestResult {
    let dir = tempfile::tempdir()?;
    let restored_dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Docker"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Worker")?;
    let old = write(
        &store,
        None,
        K::Container,
        &[
            ("name", "worker"),
            ("runtime_object_id", "formerly"),
            ("runtime_lifetime", "old creation"),
        ],
    )?;
    link(&store, &workload, &old, R::Contains)?;
    link(&store, &workload, &runtime, R::RunsOn)?;
    link(&store, &old, &runtime, R::RunsOn)?;
    let service = create(&store, &operator(), K::Service, "Old service")?;
    link(&store, &old, &service, R::Contains)?;
    let mut request = api::ContainerRecording {
        source: Some(old.clone()),
        workload: Some(workload.clone()),
        runtime: Some(runtime.clone()),
        fields: vec![
            text_field("name", "worker"),
            text_field("runtime_object_id", "new"),
            text_field("runtime_lifetime", "new creation"),
        ],
        retire_old: true,
        ..Default::default()
    };
    let base = store.usage()?;
    let Reply::ContainerRecordingReview(review) = call(
        &store,
        &operator(),
        Command::PrepareContainerRecording(api::ContainerRecording {
            workload: None,
            runtime: None,
            ..request.clone()
        }),
    )?
    else {
        return Err("recording review".into());
    };
    assert_eq!(review.workload.unwrap().target, Some(workload.clone()));
    assert_eq!(review.runtime.unwrap().target, Some(runtime.clone()));
    assert_eq!(store.usage()?, base);
    let restart = api::ContainerRecording {
        fields: vec![
            text_field("name", "worker"),
            text_field("runtime_object_id", "formerly"),
            text_field("runtime_lifetime", "old creation"),
        ],
        existing: Some(old.clone()),
        ..request.clone()
    };
    assert!(
        matches!(record_command(&store, &operator(), restart, base.revision), Err(Error::Rejected(cause)) if matches!(*cause, Error::Conflict))
    );
    assert_eq!(store.usage()?, base);
    let mut restricted = operator();
    restricted.grants[0].write = Fields::Selected(vec![
        "name".into(),
        "runtime_object_id".into(),
        "runtime_lifetime".into(),
        "relations".into(),
    ]);
    assert!(
        matches!(record_command(&store, &restricted, request.clone(), base.revision), Err(Error::Rejected(cause)) if matches!(*cause, Error::Denied))
    );
    assert_eq!(store.usage()?, base);
    let result = record_command(&store, &operator(), request.clone(), base.revision)?;
    let Reply::Mutation(saved) = &result else {
        return Err("mutation".into());
    };
    let new = saved.targets[0].clone();
    assert_ne!(new, old);
    assert_eq!(saved.targets[1], old);
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(new.clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("instance detail".into());
    };
    assert_eq!(detail.relations.len(), 2);
    assert!(
        detail
            .relations
            .iter()
            .any(|r| r.from.as_ref() == Some(&workload) && r.to.as_ref() == Some(&new))
    );
    assert!(
        detail
            .relations
            .iter()
            .any(|r| r.from.as_ref() == Some(&new) && r.to.as_ref() == Some(&runtime))
    );
    write(
        &store,
        Some(&new),
        K::Container,
        &[("name", "Renamed after recording")],
    )?;
    assert_eq!(
        record_command(&store, &operator(), request.clone(), base.revision)?,
        result
    );
    request.recover_rejection = true;
    let before_replay = store.usage()?;
    assert_eq!(
        record_command(&store, &operator(), request.clone(), base.revision)?,
        result
    );
    assert_eq!(store.usage()?, before_replay);
    request.recover_rejection = false;
    request.fields[0] = text_field("name", "Different attempt");
    assert!(matches!(
        record_command(&store, &operator(), request.clone(), base.revision),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    let mut other_actor = operator();
    other_actor.actor = "other-operator".into();
    assert!(matches!(
        record_command(&store, &other_actor, request.clone(), base.revision),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    request.fields[0] = text_field("name", "worker");
    let Reply::ContainerRecordingReview(review) = call(
        &store,
        &operator(),
        Command::PrepareContainerRecording(request.clone()),
    )?
    else {
        return Err("collision review".into());
    };
    assert_eq!(review.existing.unwrap().target, Some(new.clone()));
    let mut image = Vec::new();
    store.export(&mut image)?;
    drop(store);
    let reopened = Store::open(dir.path(), policy())?;
    assert_eq!(
        record_command(&reopened, &operator(), request.clone(), base.revision)?,
        result
    );
    let restored = Store::restore(restored_dir.path(), &image, policy(), image.len() as u64)?;
    assert_eq!(
        record_command(&restored, &operator(), request.clone(), base.revision)?,
        result
    );
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&workload)?,
        AssetRef::try_from(&runtime)?,
        AssetRef::try_from(&old)?,
    ]);
    assert!(matches!(
        record_command(&reopened, &restricted, request.clone(), base.revision),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    let mut cursor = None;
    loop {
        let report = reopened.cleanup(2000, cursor.as_deref())?;
        cursor = report.cursor;
        if cursor.is_none() {
            break;
        }
    }
    let after_cleanup = reopened.usage()?;
    assert!(matches!(
        record_command(&reopened, &operator(), request, base.revision),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    assert_eq!(reopened.usage()?, after_cleanup);
    assert_eq!(reopened.asset(AssetRef::try_from(&new)?)?.target, Some(new));
    Ok(())
}

// Replaying a committed recording whose instance was subsequently removed must
// permit recovery without recreating that instance or disclosing a stale target.
#[test]
fn contextual_container_recording_removed_result_is_unavailable() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Deployment")?;
    let request = api::ContainerRecording {
        source: Some(workload.clone()),
        workload: Some(workload),
        runtime: Some(runtime),
        fields: vec![text_field("name", "Partial worker")],
        ..Default::default()
    };
    let base = store.usage()?.revision;
    let Reply::Mutation(saved) = record_command(&store, &operator(), request.clone(), base)? else {
        return Err("mutation".into());
    };
    let instance = saved.targets[0].clone();
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(instance.clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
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
    let before = store.usage()?;
    assert!(matches!(
        record_command(&store, &operator(), request, base),
        Err(Error::AttemptOutcomeUnavailable)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Exact identity establishes the record, not that a retired historical instance
// is an eligible current replacement. Its lifecycle is disclosed only if readable.
#[test]
fn contextual_container_recording_reviews_retired_match() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Deployment")?;
    let old = create(&store, &operator(), K::Container, "Former instance")?;
    let retired = write(
        &store,
        None,
        K::Container,
        &[
            ("name", "Historical instance"),
            ("runtime_object_id", "retired-id"),
            ("runtime_lifetime", "retired-lifetime"),
            ("lifecycle", "ASSET_LIFECYCLE_RETIRED"),
        ],
    )?;
    for instance in [&old, &retired] {
        link(&store, &workload, instance, R::Contains)?;
        link(&store, instance, &runtime, R::RunsOn)?;
    }
    let request = api::ContainerRecording {
        source: Some(old.clone()),
        workload: Some(workload),
        runtime: Some(runtime),
        fields: vec![
            text_field("runtime_object_id", "retired-id"),
            text_field("runtime_lifetime", "retired-lifetime"),
        ],
        retire_old: true,
        existing: Some(retired.clone()),
        recover_rejection: false,
    };
    let before = store.usage()?;
    let Reply::ContainerRecordingReview(review) = call(
        &store,
        &operator(),
        Command::PrepareContainerRecording(request.clone()),
    )?
    else {
        return Err("review".into());
    };
    let existing = review.existing.ok_or("historical match")?;
    assert_eq!(existing.target, Some(retired));
    assert!(
        existing
            .fields
            .contains(&text_field("lifecycle", "ASSET_LIFECYCLE_RETIRED"))
    );
    assert!(
        matches!(record_command(&store,&operator(),request,before.revision),Err(Error::Rejected(cause)) if matches!(*cause,Error::Conflict))
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Two different attempts at the same qualified instance cannot create duplicates.
// An explicit subsequent adoption uses the exact match and preserves its fields.
#[test]
fn contextual_container_recording_concurrent_identity_and_adoption() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Deployment")?;
    link(&store, &workload, &runtime, R::RunsOn)?;
    let request = api::ContainerRecording {
        source: Some(workload.clone()),
        workload: Some(workload.clone()),
        runtime: Some(runtime.clone()),
        fields: vec![
            text_field("name", "Equal label"),
            text_field("runtime_object_id", "same-id"),
            text_field("runtime_lifetime", "same-lifetime"),
        ],
        ..Default::default()
    };
    let mut other = request.clone();
    other.fields[0] = text_field("name", "Another label");
    let base = store.usage()?.revision;
    let barrier = std::sync::Barrier::new(2);
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            barrier.wait();
            record_command(&store, &operator(), request.clone(), base)
        });
        let b = scope.spawn(|| {
            barrier.wait();
            record_command(&store, &operator(), other, base)
        });
        (a.join(), b.join())
    });
    let results = [
        a.map_err(|_| "thread failed")?,
        b.map_err(|_| "thread failed")?,
    ];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let Some(Ok(Reply::Mutation(saved))) = results.iter().find(|r| r.is_ok()) else {
        return Err("missing winner".into());
    };
    let instance = saved.targets[0].clone();
    let mut restricted = operator();
    restricted.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&workload)?,
        AssetRef::try_from(&runtime)?,
    ]);
    assert!(matches!(
        call(
            &store,
            &restricted,
            Command::PrepareContainerRecording(request.clone())
        ),
        Err(Error::Conflict)
    ));
    let current = store.usage()?;
    assert!(
        matches!(record_command(&store, &operator(), request.clone(), current.revision), Err(Error::Rejected(cause)) if matches!(*cause, Error::Conflict))
    );
    assert_eq!(store.usage()?, current);
    let mut adoption = request;
    adoption.existing = Some(instance.clone());
    let before = store.asset(AssetRef::try_from(&instance)?)?;
    let Reply::Mutation(adopted) = record_command(&store, &operator(), adoption, current.revision)?
    else {
        return Err("adoption".into());
    };
    assert_eq!(adopted.targets, vec![instance.clone()]);
    assert_eq!(store.asset(AssetRef::try_from(&instance)?)?, before);
    let incomplete = api::ContainerRecording {
        source: Some(workload.clone()),
        workload: Some(workload.clone()),
        runtime: Some(runtime.clone()),
        fields: vec![text_field("name", "Equal label")],
        ..Default::default()
    };
    let invalid = api::ContainerRecording {
        runtime: Some(workload.clone()),
        ..incomplete.clone()
    };
    let before_invalid = store.usage()?;
    assert!(
        matches!(record_command(&store, &operator(), invalid, before_invalid.revision), Err(Error::Rejected(cause)) if matches!(*cause, Error::Denied | Error::Invalid))
    );
    assert_eq!(store.usage()?, before_invalid);
    let Reply::Mutation(partial) = record_command(
        &store,
        &operator(),
        incomplete.clone(),
        before_invalid.revision,
    )?
    else {
        return Err("partial recording".into());
    };
    let Reply::Mutation(another) =
        record_command(&store, &operator(), incomplete, store.usage()?.revision)?
    else {
        return Err("independent partial recording".into());
    };
    assert_ne!(partial.targets, another.targets);
    Ok(())
}

// Selecting an independent runtime must not require disclosure of a previous
// runtime; an exact candidate's incompatible hidden owner remains opaque.
#[test]
fn contextual_container_recording_selected_runtime_and_hidden_owner() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let old_runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Hidden runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let runtime = write(
        &store,
        None,
        K::SoftwareInstallation,
        &[
            ("name", "Selected runtime"),
            ("installation_kind", "INSTALLATION_KIND_CONTAINER_RUNTIME"),
        ],
    )?;
    let workload = create(&store, &operator(), K::Workload, "Selected deployment")?;
    let hidden = create(&store, &operator(), K::Workload, "Hidden deployment")?;
    link(&store, &workload, &old_runtime, R::RunsOn)?;
    let mut actor = operator();
    actor.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&workload)?,
        AssetRef::try_from(&runtime)?,
    ]);
    actor.grants.push(Grant {
        scope: Scope::Kinds(vec![K::Container]),
        read: Fields::All,
        write: Fields::All,
        writable: true,
    });
    let request = api::ContainerRecording {
        source: Some(workload.clone()),
        workload: Some(workload.clone()),
        runtime: Some(runtime.clone()),
        fields: vec![
            text_field("name", "New worker"),
            text_field("runtime_object_id", "selected-id"),
            text_field("runtime_lifetime", "selected-lifetime"),
        ],
        ..Default::default()
    };
    let Reply::ContainerRecordingReview(review) = call(
        &store,
        &actor,
        Command::PrepareContainerRecording(request.clone()),
    )?
    else {
        return Err("recording review".into());
    };
    assert_eq!(review.runtime.unwrap().target, Some(runtime.clone()));
    record_command(&store, &actor, request.clone(), store.usage()?.revision)?;
    let existing = write(
        &store,
        None,
        K::Container,
        &[
            ("name", "Existing"),
            ("runtime_object_id", "hidden-id"),
            ("runtime_lifetime", "hidden-lifetime"),
        ],
    )?;
    link(&store, &hidden, &existing, R::Contains)?;
    link(&store, &existing, &runtime, R::RunsOn)?;
    let collision = api::ContainerRecording {
        fields: vec![
            text_field("name", "Existing"),
            text_field("runtime_object_id", "hidden-id"),
            text_field("runtime_lifetime", "hidden-lifetime"),
        ],
        ..request
    };
    assert!(matches!(
        call(
            &store,
            &actor,
            Command::PrepareContainerRecording(collision)
        ),
        Err(Error::Conflict)
    ));
    Ok(())
}

// An explicit clear retires a version claim; it is not an immutable version
// assertion that prevents subsequently identifying an unknown release.
#[test]
fn cleared_unknown_release_version_can_be_identified() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let release = create(&store, &operator(), K::SoftwareRelease, "Unknown release")?;
    call(
        &store,
        &operator(),
        Command::Write(api::Write {
            target: Some(release.clone()),
            expected: Some(1),
            kind: K::SoftwareRelease as i32,
            changes: vec![wire::Field {
                name: "version".into(),
                value: Some(wire::field::Value::Clear(wire::NullValue::NullValue as i32)),
            }],
            ..Default::default()
        }),
    )?;
    let installation = create(&store, &operator(), K::SoftwareInstallation, "Installed")?;
    link(&store, &installation, &release, R::InstalledRelease)?;
    write(
        &store,
        Some(&release),
        K::SoftwareRelease,
        &[("version", "Vendor build 1")],
    )?;
    Ok(())
}

// Ordered launch references have a fixed eight-path ceiling and reject duplicate
// paths without sorting away their effective merge order.
#[test]
fn compose_reference_validation_preserves_order_and_bounds_work() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let eight = (0..8)
        .map(|n| format!("/project/{n}.yml"))
        .collect::<Vec<_>>()
        .join("\n");
    let target = write(
        &store,
        None,
        K::Workload,
        &[("name", "Bounded recipe"), ("compose_files", &eight)],
    )?;
    let before = store.usage()?;
    assert!(matches!(
        write(
            &store,
            Some(&target),
            K::Workload,
            &[("compose_files", &format!("{eight}\n/project/extra.yml"))]
        ),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        write(
            &store,
            Some(&target),
            K::Workload,
            &[("compose_files", "/project/base.yml\n/project/base.yml")]
        ),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    let asset = store.asset(AssetRef::try_from(&target)?)?;
    assert!(
        asset
            .intended
            .iter()
            .filter_map(|v| v.field.as_ref())
            .any(|v| v == &text_field("compose_files", &eight))
    );
    Ok(())
}

// The page resolves only its visible workload/container owners through the
// common mechanism. Hidden owner fields are not confused with unassigned ones.
#[test]
fn workload_page_ownership_is_bounded_redacted_and_read_only() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let workload = create(&store, &operator(), K::Workload, "Alpha deployment")?;
    create(&store, &operator(), K::Workload, "Other deployment")?;
    store.workspace(
        &operator(),
        api::Request {
            working: Some(api::WorkingContext {
                expected: Some(store.usage()?.revision),
                ..Default::default()
            }),
            command: Some(Command::Responsibility(api::Responsibility {
                target: Some(workload.clone()),
                expected: Some(1),
                action: api::ResponsibilityAction::Apply as i32,
                changes: vec![api::ResponsibilityAssignment {
                    facet: api::ResponsibilityFacet::ClaimedOwner as i32,
                    mode: api::AssignmentMode::Explicit as i32,
                    party: Some(api::PartyRef {
                        issuer: "company.example".into(),
                        subject: "research".into(),
                        name: "Research team".into(),
                        kind: api::PartyKind::Team as i32,
                    }),
                    contact: Some("private contact".into()),
                    ..Default::default()
                }],
                ..Default::default()
            })),
        },
        100,
    )?;
    let Reply::Mutation(children) = call(
        &store,
        &operator(),
        Command::Write(api::Write {
            kind: K::Container as i32,
            parent: Some(workload.clone()),
            changes: vec![text_field("name", "Owned instance")],
            ..Default::default()
        }),
    )?
    else {
        return Err("child".into());
    };
    // Complete fixture workers before measuring reads of the durable inventory.
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let request = api::Query {
        kinds: vec![K::Workload as i32],
        include_context: true,
        limit: 1,
        columns: vec!["name".into()],
        ..Default::default()
    };
    let before = store.usage()?;
    // Completed syncs can belong to setup, and the snapshot clock advances on
    // reads. The journal cursor observes actual new durable mutation entries.
    let engine = store.diagnostic_database().engine();
    let journal = engine.oplog_read_since(0)?.ok_or("journal required")?;
    let next_entry = journal
        .last()
        .ok_or("fixture journal empty")?
        .index
        .checked_add(1)
        .ok_or("journal index overflow")?;
    let Reply::Page(page) = call(&store, &operator(), Command::Query(request.clone()))? else {
        return Err("page".into());
    };
    assert_eq!(page.total, 2);
    assert_eq!(page.contexts.len(), 1);
    let owner = page.contexts[0]
        .responsibility
        .as_ref()
        .ok_or("page ownership missing")?;
    assert_eq!(owner.party.as_ref().ok_or("party")?.subject, "research");
    assert!(owner.contact.is_none());
    assert!(owner.source.is_none());
    let Reply::Page(instances) = call(
        &store,
        &operator(),
        Command::Query(api::Query {
            kinds: vec![K::Container as i32],
            include_context: true,
            limit: 1,
            columns: vec!["name".into()],
            ..Default::default()
        }),
    )?
    else {
        return Err("instances".into());
    };
    assert_eq!(instances.items[0].target.as_ref(), children.targets.first());
    let inherited = instances.contexts[0]
        .responsibility
        .as_ref()
        .ok_or("inherited ownership")?;
    assert_eq!(
        inherited.status,
        api::ResponsibilityStatus::Inherited as i32
    );
    assert_eq!(inherited.party.as_ref().ok_or("party")?.subject, "research");
    assert!(inherited.contact.is_none());
    assert!(inherited.source.is_none());
    let mut limited = operator();
    limited.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    let Reply::Page(hidden) = call(&store, &limited, Command::Query(request))? else {
        return Err("page".into());
    };
    assert!(hidden.contexts[0].responsibility.is_none());
    assert_eq!(store.usage()?, before);
    assert!(
        engine
            .oplog_read_since(next_entry)?
            .ok_or("journal required")?
            .is_empty(),
        "read-only queries appended journal entries"
    );
    let plans = store
        .diagnostic_database()
        .query_registry()
        .top_by_impact(64);
    assert!(
        plans
            .iter()
            .any(|q| q.canonical_query.contains("n.facet = $facet")
                && !q.canonical_query.contains("contact: n.contact")
                && q.last_plan
                    .as_ref()
                    .is_some_and(|p| p.contains("omloom_parent(parent)"))),
        "owner page plans: {:?}",
        plans
            .iter()
            .filter(|q| q.canonical_query.contains("facet"))
            .map(|q| (&q.canonical_query, &q.last_plan))
            .collect::<Vec<_>>()
    );
    // A real mutation must be visible to the same observer, so an empty or
    // disconnected diagnostic source cannot make the read-only assertion pass.
    create(
        &store,
        &operator(),
        K::Workload,
        "Write observation control",
    )?;
    assert!(
        !engine
            .oplog_read_since(next_entry)?
            .ok_or("journal required")?
            .is_empty()
    );
    Ok(())
}
