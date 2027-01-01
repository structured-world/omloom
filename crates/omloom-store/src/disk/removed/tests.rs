use super::*;
use crate::{Budget, CLASSES, Policy, disk::Store};
use omloom_contracts::ids::IncarnationId;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn target() -> AssetRef {
    AssetRef {
        asset: AssetId::generate(),
        incarnation: IncarnationId::generate(),
    }
}

// A removed duplicate leads to the resource that stayed, in that resource's own life, while
// a plain removal leads nowhere. Neither identity can be given out again, also after reopen.
#[test]
fn only_a_removed_duplicate_leads_to_the_resource_that_stayed() -> TestResult {
    let budget = Budget {
        rows: 16,
        bytes: 65_536,
    };
    let policy = Policy {
        classes: [budget; CLASSES],
        total_bytes: 1_048_576,
        detail_age_ms: 1000,
        physical_reservation_max_ms: 1000,
        review_age_ms: 500,
        review_per_source: budget,
        batch_rows: 16,
    };
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy.clone())?;
    let (duplicate, retired, stayed) = (target(), target(), target());
    let mut tx = store.begin()?;
    tx.mark_removed(duplicate, Some(stayed))?;
    tx.mark_removed(retired, None)?;
    tx.commit()?;
    drop(store);

    let store = Store::open(dir.path(), policy)?;
    let tx = store.begin()?;
    for (gone, retained) in [(duplicate, Some(stayed)), (retired, None)] {
        let removed = tx.removed(gone.asset)?.ok_or("removal")?;
        assert_eq!(removed.target, gone);
        assert_eq!(removed.retained, retained);
        assert!(matches!(
            tx.require_not_removed(gone.asset),
            Err(Error::Conflict)
        ));
    }
    assert!(tx.removed(stayed.asset)?.is_none());
    tx.require_not_removed(stayed.asset)?;
    Ok(())
}
