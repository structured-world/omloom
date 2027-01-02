//! Reproducible current-workspace qualification through the actual bounded import API.
use omloom_contracts::{wire::AssetKind, workspace as api};
use omloom_store::{Budget, CLASSES, Policy, Store, workspace::*};
use prost::Message;
use std::{
    error::Error,
    time::{Duration, Instant},
};
fn main() -> Result<(), Box<dyn Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .ok_or("Supply the inventory size")?
        .parse()?;
    if !(100..=10_000).contains(&count) {
        return Err("Size must be between 100 and 10000".into());
    }
    let directory = tempfile::tempdir()?;
    let policy = Policy {
        classes: [Budget {
            rows: 100_000,
            bytes: 64 * 1_048_576,
        }; CLASSES],
        total_bytes: 256 * 1_048_576,
        detail_age_ms: 60_000,
        physical_reservation_max_ms: 60_000,
        review_age_ms: 60_000,
        review_per_source: Budget {
            rows: 512,
            bytes: 2 * 1_048_576,
        },
        batch_rows: 128,
    };
    let memory_mib: u64 = std::env::args()
        .nth(2)
        .ok_or("Supply statement memory in MiB")?
        .parse()?;
    let store = Store::open_with_query_memory(
        directory.path(),
        policy.clone(),
        memory_mib
            .checked_mul(1_048_576)
            .ok_or("Memory size overflow")?,
    )?;
    println!("statement memory={memory_mib} MiB");
    let context = Context {
        actor: "benchmark".into(),
        fixture: "benchmark".into(),
        grants: vec![Grant {
            scope: Scope::All,
            read: Fields::All,
            write: Fields::All,
            writable: true,
        }],
        teams: Vec::new(),
        recipients: Vec::new(),
        schema_admin: true,
        authority_revision: 1,
    };
    let execute = |command| {
        store.workspace(
            &context,
            api::Request {
                command: Some(command),
                working: Some(api::WorkingContext::default()),
            },
            100,
        )
    };
    let start = Instant::now();
    for base in (0..count).step_by(128) {
        let mut csv = String::from("external_id,name\n");
        for index in base..(base + 128).min(count) {
            csv.push_str(&format!("host-{index},edge-{index:05}\n"));
        }
        let response = execute(api::request::Command::Import(api::Import {
            csv,
            source: "qualification".into(),
            kind: AssetKind::Device as i32,
            mappings: vec![api::Mapping {
                source: "name".into(),
                field: "name".into(),
            }],
            ..Default::default()
        }))
        .map_err(|error| format!("Preview at row {base}: {error}"))?;
        let Some(api::reply::Result::Preview(preview)) = response.result else {
            return Err("Expected preview".into());
        };
        execute(api::request::Command::Import(api::Import {
            preview: Some(preview.id.ok_or("Invalid fixture CSV")?),
            ..Default::default()
        }))
        .map_err(|error| format!("Accept at row {base}: {error}"))?;
        if base % 1024 == 0 {
            println!("Accepted {} resources", (base + 128).min(count));
        }
    }
    println!("Seeded {count} resources in {:?}", start.elapsed());
    store.diagnostic_database().persist()?;
    let mut taps = Vec::new();
    for partition in coordinode_storage::engine::partition::Partition::all() {
        let (tap, _) = store
            .diagnostic_database()
            .engine()
            .tap_writes(*partition)?;
        taps.push(tap);
    }
    let before = store.usage()?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    for search in ["", "edge-00042", "edge"] {
        let mut samples = Vec::with_capacity(30);
        for _ in 0..30 {
            let start = Instant::now();
            let response = execute(api::request::Command::Query(api::Query {
                limit: 25,
                search: search.into(),
                columns: vec!["name".into()],
                ..Default::default()
            }))?;
            let Some(api::reply::Result::Page(page)) = response.result else {
                return Err("Expected page".into());
            };
            if search == "edge-00042" {
                assert_eq!(page.total, 1);
            } else {
                assert_eq!(page.total, count as u64);
            }
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        println!(
            "query={search:?} P50={:?} P95={:?} P99={:?}",
            samples[15], samples[28], samples[29]
        );
    }
    // Nothing here has an owner, so every resource starts the hierarchy.
    for view in [api::View::Hardware, api::View::Overview] {
        top_level(&execute, view, 25)?;
    }
    assert_eq!(store.usage()?, before, "Retrieval must not write");
    for tap in taps {
        let writes = tap.take();
        assert_eq!(
            writes,
            coordinode_storage::engine::tap::Tapped::Keys(Vec::new()),
            "Unexpected {:?} write during retrieval: {writes:?}",
            tap.partition()
        );
    }
    assert_eq!(
        store.diagnostic_database().engine().journal_syncs(),
        syncs,
        "Retrieval must not sync the journal"
    );
    println!(
        "logical bytes={} rows={}",
        before.bytes.iter().sum::<u64>(),
        before.rows.iter().sum::<u64>()
    );
    level_case(&policy, &context, count, memory_mib * 1_048_576)?;
    defined_search_case(&policy, &context, count)?;
    projection_cases(&policy, &context)?;
    network_case(&policy, &context)?;
    responsibility_case(&policy, &context)?;
    prefix_case(&policy, &context)?;
    deep_roots_case(&policy, &context)?;
    Ok(())
}

/// Reads one page `samples` times and fails when its P99 exceeds the browse limit.
fn limited_page(
    name: &str,
    samples: usize,
    read: impl Fn() -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    const LIMIT: Duration = Duration::from_secs(2);
    let mut elapsed = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = Instant::now();
        read()?;
        elapsed.push(start.elapsed());
    }
    elapsed.sort_unstable();
    // Nearest-rank quantile.
    let quantile = |percent: usize| elapsed[(samples * percent).div_ceil(100) - 1];
    let p99 = quantile(99);
    println!(
        "{name} P50={:?} P95={:?} P99={p99:?}",
        quantile(50),
        quantile(95)
    );
    if p99 >= LIMIT {
        return Err(format!("{name}: P99 {p99:?} exceeds {LIMIT:?}").into());
    }
    Ok(())
}

/// Searches a defined field that holds one text on every device and another on one of a
/// hundred: first whether anything matches, then for the first page.
fn defined_search_case(
    policy: &Policy,
    context: &Context,
    count: usize,
) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy.clone())?;
    let execute = |command| -> Result<Reply, Box<dyn Error>> {
        let request = api::Request {
            command: Some(command),
            working: Some(api::WorkingContext::default()),
        };
        let reply = store.workspace(context, request, 100)?;
        reply.result.ok_or_else(|| "Expected reply".into())
    };
    let Reply::Definitions(definitions) = execute(Command::Definition(api::Definition {
        name: "Note".into(),
        kinds: vec![AssetKind::Device as i32],
        r#type: api::FieldType::Text as i32,
        searchable: true,
        ..Default::default()
    }))?
    else {
        return Err("Expected definitions".into());
    };
    let note = definitions
        .items
        .iter()
        .find(|definition| definition.name == "Note")
        .ok_or("Missing definition")?
        .id
        .clone();
    for base in (0..count).step_by(128) {
        let mut csv = String::from("external_id,name,note\n");
        for index in base..(base + 128).min(count) {
            let rare = if index % 100 == 0 { " rare" } else { "" };
            csv.push_str(&format!("host-{index},edge-{index:05},common{rare}\n"));
        }
        let mapping = |source: &str, field: &str| api::Mapping {
            source: source.into(),
            field: field.into(),
        };
        let Reply::Preview(preview) = execute(Command::Import(api::Import {
            csv,
            source: "qualification".into(),
            kind: AssetKind::Device as i32,
            mappings: vec![mapping("name", "name"), mapping("note", &note)],
            ..Default::default()
        }))?
        else {
            return Err("Expected preview".into());
        };
        execute(Command::Import(api::Import {
            preview: Some(preview.id.ok_or("Invalid fixture CSV")?),
            ..Default::default()
        }))?;
    }
    for (search, matching) in [("common", count), ("rare", count.div_ceil(100))] {
        let query = api::Query {
            limit: 25,
            search: search.into(),
            columns: vec!["name".into()],
            ..Default::default()
        };
        limited_page(&format!("defined {search} presence"), 30, || {
            let Reply::QueryPresence(found) = execute(Command::QueryPresence(query.clone()))?
            else {
                return Err("Expected presence".into());
            };
            assert!(found.present);
            Ok(())
        })?;
        limited_page(&format!("defined {search} page"), 30, || {
            let Reply::BrowsePage(page) = execute(Command::Browse(api::Browse {
                query: Some(query.clone()),
                ..Default::default()
            }))?
            else {
                return Err("Expected page".into());
            };
            assert_eq!(page.items.len(), matching.min(25));
            Ok(())
        })?;
    }
    Ok(())
}

/// Filters by an owner that four hundred interfaces inherit from a hundred servers.
fn responsibility_case(policy: &Policy, context: &Context) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    use omloom_contracts::wire::{AssetRef, Field, field};
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy.clone())?;
    let execute = |command, expected| -> Result<Reply, Box<dyn Error>> {
        let request = api::Request {
            command: Some(command),
            working: Some(api::WorkingContext {
                expected,
                ..Default::default()
            }),
        };
        let reply = store.workspace(context, request, 100)?;
        reply.result.ok_or_else(|| "Expected reply".into())
    };
    let create = |kind: AssetKind, name: String, parent: Option<AssetRef>| {
        let write = Command::Write(api::Write {
            kind: kind as i32,
            parent,
            changes: vec![Field {
                name: "name".into(),
                value: Some(field::Value::Text(name)),
            }],
            ..Default::default()
        });
        match execute(write, None)? {
            Reply::Mutation(created) => Ok::<_, Box<dyn Error>>(created.targets[0].clone()),
            _ => Err("Expected resource".into()),
        }
    };
    for index in 0..100 {
        let server = create(AssetKind::Device, format!("Server {index:03}"), None)?;
        let revision = store
            .asset((&server).try_into().map_err(|_| "Invalid reference")?)?
            .revision;
        let subject = if index % 2 == 0 { "even" } else { "odd" };
        let assign = Command::Responsibility(api::Responsibility {
            target: Some(server.clone()),
            expected: Some(revision),
            action: api::ResponsibilityAction::Apply as i32,
            changes: vec![api::ResponsibilityAssignment {
                facet: api::ResponsibilityFacet::ClaimedOwner as i32,
                mode: api::AssignmentMode::Explicit as i32,
                party: Some(api::PartyRef {
                    issuer: "company.example".into(),
                    subject: subject.into(),
                    kind: api::PartyKind::Team as i32,
                    name: subject.into(),
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        execute(assign, Some(store.usage()?.revision))?;
        for port in 0..4 {
            create(
                AssetKind::Interface,
                format!("NIC {index:03}-{port}"),
                Some(server.clone()),
            )?;
        }
    }
    let query = api::Query {
        limit: 25,
        include_context: true,
        responsibility: Some(api::ResponsibilityFilter {
            facet: api::ResponsibilityFacet::ClaimedOwner as i32,
            issuer: "company.example".into(),
            subject: "even".into(),
        }),
        ..Default::default()
    };
    limited_page("inherited owner filter", 100, || {
        let Reply::Page(page) = execute(Command::Query(query.clone()), None)? else {
            return Err("Expected page".into());
        };
        assert_eq!((page.total, page.items.len()), (250, 25));
        Ok(())
    })
}

/// The largest selection of the deepest places, without an ancestor in common, and a focus
/// one place further: its size must neither refuse the page nor slow it down.
fn deep_roots_case(policy: &Policy, context: &Context) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    use omloom_contracts::wire::{AssetRef, Field, field};
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy.clone())?;
    let execute = |command| -> Result<Reply, Box<dyn Error>> {
        let request = api::Request {
            command: Some(command),
            working: Some(api::WorkingContext::default()),
        };
        let reply = store.workspace(context, request, 100)?;
        reply.result.ok_or_else(|| "Expected reply".into())
    };
    let create = |kind: AssetKind, name: &str, parent: Option<AssetRef>| {
        let write = Command::Write(api::Write {
            kind: kind as i32,
            parent,
            changes: vec![Field {
                name: "name".into(),
                value: Some(field::Value::Text(name.into())),
            }],
            ..Default::default()
        });
        match execute(write)? {
            Reply::Mutation(created) => Ok::<_, Box<dyn Error>>(created.targets[0].clone()),
            _ => Err("Expected resource".into()),
        }
    };
    let mut roots = Vec::with_capacity(MAX_BULK);
    for index in 0..MAX_BULK {
        let mut place = create(AssetKind::Site, &format!("site-{index}"), None)?;
        for _ in 0..14 {
            place = create(AssetKind::Location, "room", Some(place))?;
        }
        roots.push(create(AssetKind::Device, "edge", Some(place))?);
    }
    let query = api::Query {
        limit: 25,
        focus: Some(create(AssetKind::Port, "31", Some(roots[0].clone()))?),
        roots,
        level_only: true,
        include_context: true,
        ..Default::default()
    };
    limited_page("deep separate roots", 30, || {
        let Reply::Page(page) = execute(Command::Query(query.clone()))? else {
            return Err("Expected page".into());
        };
        assert_eq!(page.root_paths.len(), MAX_BULK);
        assert!(page.focus_path.is_some());
        Ok(())
    })
}

/// Opens a prefix with a hundred recorded addresses.
fn prefix_case(policy: &Policy, context: &Context) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy.clone())?;
    let execute = |command, expected| -> Result<Reply, Box<dyn Error>> {
        let request = api::Request {
            command: Some(command),
            working: Some(api::WorkingContext {
                expected,
                ..Default::default()
            }),
        };
        let reply = store.workspace(context, request, 100)?;
        reply.result.ok_or_else(|| "Expected reply".into())
    };
    let mut prefix = None;
    for suffix in 10..110 {
        let address = Command::Address(api::Address {
            address: Some(match prefix {
                None => format!("192.0.2.{suffix}/24"),
                Some(_) => format!("192.0.2.{suffix}"),
            }),
            create_prefix: prefix.is_none(),
            prefix: prefix.clone(),
            ..Default::default()
        });
        let Reply::Mutation(saved) = execute(address, Some(store.usage()?.revision))? else {
            return Err("Expected address".into());
        };
        if prefix.is_none() {
            prefix = Some(saved.targets[1].clone());
        }
    }
    let query = api::Query {
        limit: 25,
        focus: prefix,
        kinds: vec![AssetKind::AddressReference as i32],
        columns: vec!["address".into()],
        ..Default::default()
    };
    limited_page("prefix members", 100, || {
        let Reply::Page(page) = execute(Command::Query(query.clone()), None)? else {
            return Err("Expected page".into());
        };
        assert_eq!((page.total, page.items.len()), (100, 25));
        Ok(())
    })
}

/// Browses one ownership level of `count` devices in a single rack.
fn level_case(
    policy: &Policy,
    context: &Context,
    count: usize,
    memory: u64,
) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    let directory = tempfile::tempdir()?;
    let store = Store::open_with_query_memory(directory.path(), policy.clone(), memory)?;
    let execute = |command| {
        store.workspace(
            context,
            api::Request {
                command: Some(command),
                working: Some(api::WorkingContext::default()),
            },
            100,
        )
    };
    let Some(Reply::Mutation(created)) = execute(Command::Write(api::Write {
        kind: AssetKind::Rack as i32,
        changes: vec![omloom_contracts::wire::Field {
            name: "name".into(),
            value: Some(omloom_contracts::wire::field::Value::Text("R07".into())),
        }],
        ..Default::default()
    }))?
    .result
    else {
        return Err("Expected rack".into());
    };
    let rack = created.targets[0].clone();
    for base in (0..count).step_by(128) {
        let mut csv = String::from("external_id,name\n");
        for index in base..(base + 128).min(count) {
            csv.push_str(&format!("host-{index},edge-{index:05}\n"));
        }
        let response = execute(Command::Import(api::Import {
            csv,
            source: "qualification".into(),
            kind: AssetKind::Device as i32,
            mappings: vec![api::Mapping {
                source: "name".into(),
                field: "name".into(),
            }],
            parent: Some(rack.clone()),
            ..Default::default()
        }))?;
        let Some(Reply::Preview(preview)) = response.result else {
            return Err("Expected preview".into());
        };
        execute(Command::Import(api::Import {
            preview: Some(preview.id.ok_or("Invalid fixture CSV")?),
            ..Default::default()
        }))?;
    }
    let before = store.usage()?;
    for view in [api::View::Hardware, api::View::Overview] {
        browse_level(&execute, view, &rack, count)?;
    }
    scoped_search(&execute, &rack)?;
    assert_eq!(store.usage()?, before, "Browsing must not write");
    Ok(())
}

/// Searches everything while the work is limited to one rack.
fn scoped_search(
    execute: &impl Fn(api::request::Command) -> Result<api::Reply, omloom_store::Error>,
    rack: &omloom_contracts::wire::AssetRef,
) -> Result<(), Box<dyn Error>> {
    let wide = api::Query {
        search: "edge".into(),
        limit: 25,
        columns: vec!["name".into(), "description".into(), "cidr".into()],
        sort: "name".into(),
        include_context: true,
        omit_host_local: true,
        ..Default::default()
    };
    let browse = api::Browse {
        query: Some(wide),
        after: None,
        scope: Some(Box::new(api::WorkingScope {
            roots: vec![rack.clone()],
            network: None,
        })),
    };
    let bytes = std::cell::Cell::new(0);
    limited_page("scoped search", 100, || {
        let reply = execute(api::request::Command::Browse(browse.clone()))?;
        bytes.set(reply.encoded_len());
        Ok(())
    })?;
    println!("scoped search reply_bytes={}", bytes.get());
    Ok(())
}

fn browse_level(
    execute: &impl Fn(api::request::Command) -> Result<api::Reply, omloom_store::Error>,
    view: api::View,
    rack: &omloom_contracts::wire::AssetRef,
    count: usize,
) -> Result<(), Box<dyn Error>> {
    // Time successive pages by their depth, so cost that grows with depth shows.
    let mut elapsed = Vec::with_capacity(count.div_ceil(25));
    let mut read = 0;
    let mut after = None;
    let mut ended = false;
    loop {
        let start = Instant::now();
        let current = level_page(execute, view, Some(rack.clone()), after)?;
        elapsed.push(start.elapsed());
        read += current.items.len();
        after = current.items.last().map(|item| api::ShownResource {
            target: item.target.clone(),
            revision: item.revision,
        });
        if !current.more {
            ended = true;
            break;
        }
        // A wide level needs only enough pages to show the cost of one page.
        if elapsed.len() >= 20 && count > 1_000 {
            break;
        }
    }
    if ended {
        assert_eq!(read, count, "Every child appears exactly once");
    }
    println!(
        "level {view:?} children={count} first={:?} last_read={:?} pages={}",
        elapsed[0],
        elapsed[elapsed.len() - 1],
        elapsed.len()
    );
    top_level(execute, view, 1)
}

/// Reads the level without an owner, `shown` rows of which fill its first page.
fn top_level(
    execute: &impl Fn(api::request::Command) -> Result<api::Reply, omloom_store::Error>,
    view: api::View,
    shown: usize,
) -> Result<(), Box<dyn Error>> {
    let mut samples = Vec::with_capacity(9);
    for _ in 0..9 {
        let start = Instant::now();
        assert_eq!(level_page(execute, view, None, None)?.items.len(), shown);
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    println!(
        "level {view:?} top shown={shown} P50={:?} max={:?}",
        samples[4], samples[8]
    );
    Ok(())
}

/// The request of the navigator in the browser, with everything its rows show.
fn level_page(
    execute: &impl Fn(api::request::Command) -> Result<api::Reply, omloom_store::Error>,
    view: api::View,
    focus: Option<omloom_contracts::wire::AssetRef>,
    after: Option<api::ShownResource>,
) -> Result<api::BrowsePage, Box<dyn Error>> {
    let reply = execute(api::request::Command::Browse(api::Browse {
        query: Some(api::Query {
            view: view as i32,
            limit: 25,
            columns: vec!["name".into(), "description".into()],
            sort: "name".into(),
            level_only: true,
            include_context: true,
            omit_host_local: true,
            focus,
            ..Default::default()
        }),
        after,
        scope: None,
    }))?;
    match reply.result {
        Some(api::reply::Result::BrowsePage(page)) => Ok(page),
        _ => Err("Expected page".into()),
    }
}

fn projection_cases(policy: &Policy, context: &Context) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    use omloom_contracts::wire::{Field, RelationKind, field};
    for wide in [false, true] {
        let directory = tempfile::tempdir()?;
        let store = Store::open(directory.path(), policy.clone())?;
        let execute = |command| {
            store.workspace(
                context,
                api::Request {
                    command: Some(command),
                    working: Some(api::WorkingContext::default()),
                },
                100,
            )
        };
        let field = |name: &str, value: String| Field {
            name: name.into(),
            value: Some(field::Value::Text(value)),
        };
        let mut columns = vec!["name".to_owned()];
        if wide {
            for index in 0..11 {
                let name = format!("Payload {index}");
                let Some(Reply::Definitions(definitions)) =
                    execute(Command::Definition(api::Definition {
                        name: name.clone(),
                        kinds: vec![AssetKind::Device as i32],
                        r#type: api::FieldType::Text as i32,
                        ..Default::default()
                    }))?
                    .result
                else {
                    return Err("Expected definitions".into());
                };
                columns.push(
                    definitions
                        .items
                        .iter()
                        .find(|d| d.name == name)
                        .ok_or("Missing definition")?
                        .id
                        .clone(),
                );
            }
        }
        // Enough placed resources for a probe that reads them all per candidate to show.
        let parents = if wide { 25 } else { 64 };
        for index in 0..parents {
            let mut changes = vec![field("name", format!("device-{index:02}"))];
            if wide {
                changes.extend(
                    columns[1..]
                        .iter()
                        .map(|name| field(name, "x".repeat(2048))),
                );
            }
            let Some(Reply::Mutation(parent)) = execute(Command::Write(api::Write {
                kind: AssetKind::Device as i32,
                changes,
                ..Default::default()
            }))?
            .result
            else {
                return Err("Expected resource".into());
            };
            if !wide {
                for (kind, relation) in [
                    (AssetKind::Device, RelationKind::Contains),
                    (AssetKind::Port, RelationKind::HasPort),
                ] {
                    let Some(Reply::Mutation(child)) = execute(Command::Write(api::Write {
                        kind: kind as i32,
                        changes: vec![field("name", format!("child-{index}-{kind:?}"))],
                        ..Default::default()
                    }))?
                    .result
                    else {
                        return Err("Expected child".into());
                    };
                    execute(Command::Relation(api::Relationship {
                        relation: Some(omloom_contracts::wire::Relation {
                            from: Some(parent.targets[0].clone()),
                            to: Some(child.targets[0].clone()),
                            kind: relation as i32,
                            ..Default::default()
                        }),
                        remove: false,
                    }))?;
                }
            }
        }
        let before = store.usage()?;
        let mut samples = Vec::with_capacity(9);
        let mut bytes = 0;
        for _ in 0..9 {
            let start = Instant::now();
            let response = execute(Command::Query(api::Query {
                limit: 25,
                columns: columns.clone(),
                unplaced: !wide,
                include_context: wide,
                ..Default::default()
            }))?;
            samples.push(start.elapsed());
            bytes = response.encoded_len();
            let Some(Reply::Page(page)) = response.result else {
                return Err("Expected page".into());
            };
            assert_eq!(page.total, parents);
        }
        samples.sort_unstable();
        println!(
            "projection={} P50={:?} reply_bytes={bytes} logical_bytes={}",
            if wide { "wide" } else { "unplaced" },
            samples[4],
            before.bytes.iter().sum::<u64>()
        );
        assert_eq!(store.usage()?, before);
    }
    Ok(())
}

fn network_case(policy: &Policy, context: &Context) -> Result<(), Box<dyn Error>> {
    use api::{reply::Result as Reply, request::Command};
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy.clone())?;
    let execute = |command| {
        store.workspace(
            context,
            api::Request {
                command: Some(command),
                working: Some(api::WorkingContext::default()),
            },
            100,
        )
    };
    let Some(Reply::Mutation(created)) = execute(Command::Write(api::Write {
        kind: AssetKind::SoftwareInstallation as i32,
        changes: vec![omloom_contracts::wire::Field {
            name: "name".into(),
            value: Some(omloom_contracts::wire::field::Value::Text("OS".into())),
        }],
        ..Default::default()
    }))?
    .result
    else {
        return Err("Expected installation".into());
    };
    let target = created.targets[0].clone();
    for base in (0..2048).step_by(128) {
        execute(Command::HostNetwork(api::HostNetwork {
            installation: Some(target.clone()),
            source: "collector".into(),
            basis: "b".repeat(128),
            observed_at: 100 + base as u64,
            socket_coverage: "not collected".into(),
            route_coverage: "not collected".into(),
            application_coverage: "verified".into(),
            packet_filter_coverage: "not collected".into(),
            rules: (base..base + 128)
                .map(|index| api::ApplicationRule {
                    subject: format!("{index:04}{}", "x".repeat(96)),
                    action: "allow incoming".into(),
                })
                .collect(),
            ..Default::default()
        }))?;
    }
    let before = store.usage()?;
    let mut samples = Vec::with_capacity(9);
    let mut bytes = 0;
    for _ in 0..9 {
        let start = Instant::now();
        let reply = execute(Command::Read(api::Read {
            target: Some(target.clone()),
            ..Default::default()
        }))?;
        samples.push(start.elapsed());
        bytes = reply.encoded_len();
    }
    samples.sort_unstable();
    println!(
        "projection=network P50={:?} reply_bytes={bytes} logical_bytes={}",
        samples[4],
        before.bytes.iter().sum::<u64>()
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}
