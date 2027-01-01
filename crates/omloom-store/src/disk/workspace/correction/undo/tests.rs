use super::*;
use crate::disk::workspace::host_import::recreation::RECREATION;
use api::{reply::Result as Reply, request::Command};
type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn send(store: &Store, parent: Option<AssetRef>, command: Command) -> Result<Reply> {
    let context = Context {
        actor: "operator".into(),
        fixture: "operator".into(),
        grants: vec![Grant {
            scope: Scope::All,
            read: Fields::All,
            write: Fields::All,
            writable: true,
        }],
        teams: Vec::new(),
        recipients: Vec::new(),
        schema_admin: false,
        authority_revision: 1,
    };
    let request = api::Request {
        working: Some(api::WorkingContext {
            focus: parent.map(target_wire),
            expected: Some(store.usage()?.revision),
            ..Default::default()
        }),
        command: Some(command),
    };
    store
        .workspace(&context, request, 100)?
        .result
        .ok_or(Error::Corrupt)
}

fn create(
    store: &Store,
    parent: Option<AssetRef>,
    kind: wire::AssetKind,
    name: &str,
) -> Result<AssetRef> {
    let command = Command::Write(api::Write {
        kind: kind as i32,
        parent: parent.map(target_wire),
        changes: vec![wire::Field {
            name: "name".into(),
            value: Some(field::Value::Text(name.into())),
        }],
        ..Default::default()
    });
    match send(store, parent, command)? {
        Reply::Mutation(created) => parse_target(created.targets.first()),
        _ => Err(Error::Corrupt),
    }
}

// Merging a runtime away retires what was dismissed under it. Undoing the merge
// must bring the dismissal back, or the next scan asks a settled question again.
// An open proposal is disposable: it is neither kept for the undo nor restored.
#[test]
fn undoing_a_merge_restores_dismissed_recreations_only() -> TestResult {
    let dir = tempfile::tempdir()?;
    let limit = crate::Budget {
        rows: 1000,
        bytes: 4 * 1_048_576,
    };
    let store = Store::open(
        dir.path(),
        Policy {
            classes: [limit; CLASSES],
            total_bytes: 32 * 1_048_576,
            detail_age_ms: 1000,
            physical_reservation_max_ms: 1000,
            review_age_ms: 500,
            review_per_source: limit,
            batch_rows: 128,
        },
    )?;
    let kinds = [
        wire::AssetKind::Device,
        wire::AssetKind::SoftwareInstallation,
    ];
    let mut mappings = Vec::new();
    let mut ends = [None, None];
    for kind in kinds {
        for (end, name) in ends.iter_mut().zip(["Duplicate", "Retained"]) {
            *end = Some(create(&store, *end, kind, name)?);
        }
        mappings.push(api::IdentityMapping {
            duplicate: ends[0].map(target_wire),
            retained: ends[1].map(target_wire),
            fields: vec![api::IdentityFieldChoice {
                name: "name".into(),
                use_duplicate: false,
            }],
            ..Default::default()
        });
    }
    let runtime = ends[0].ok_or("runtime")?;
    let mut tx = store.begin()?;
    for (id, open) in [("dismissed", false), ("open", true)] {
        let mut row = stored::resource_props(runtime);
        row.extend(props([
            ("source_ref", text("host mapping")),
            ("observed", Value::Int(1)),
            ("digest", Value::Binary(vec![7; 32])),
        ]));
        if open {
            row.extend(props([
                ("expires", Value::Int(400)),
                ("boot_basis", text("boot")),
                ("report", Value::Binary(vec![1])),
            ]));
        }
        tx.save_against(&RECREATION, id, row, None)?;
    }
    let before = tx.find(&RECREATION, "dismissed")?.ok_or("dismissed")?;
    tx.commit()?;

    let correct = |correction| send(&store, None, Command::CorrectIdentity(correction));
    let Reply::IdentityCorrection(plan) = correct(api::IdentityCorrection {
        decision: api::IdentityDecision::DuplicateInstallation as i32,
        mappings,
        ..Default::default()
    })?
    else {
        return Err("correction preview".into());
    };
    assert_eq!(store.begin()?.all(&RECREATION, 8)?.len(), 2);
    let Reply::IdentityCorrected(applied) = correct(api::IdentityCorrection {
        preview: Some(plan.id),
        ..Default::default()
    })?
    else {
        return Err("correction".into());
    };
    assert!(store.begin()?.all(&RECREATION, 8)?.is_empty());
    let undo = api::IdentityCorrection {
        undo: Some(applied.id),
        ..Default::default()
    };
    correct(undo.clone())?;
    assert_eq!(store.begin()?.all(&RECREATION, 8)?, vec![before.clone()]);

    // A lost reply is answered from the receipt and restores nothing twice.
    let usage = store.usage()?;
    correct(undo)?;
    assert_eq!(store.usage()?, usage);
    assert_eq!(store.begin()?.all(&RECREATION, 8)?, vec![before]);
    Ok(())
}
