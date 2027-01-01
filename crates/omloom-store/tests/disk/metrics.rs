use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};

/// The digest of every journal file.
fn journal(root: &Path) -> Result<BTreeMap<PathBuf, [u8; 32]>, Box<dyn std::error::Error>> {
    let mut pending = vec![root.join("oplog")];
    let mut files = BTreeMap::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
                continue;
            }
            assert!(kind.is_file(), "fixture must not contain links");
            let mut file = std::fs::File::open(entry.path())?;
            let mut hash = Sha256::new();
            let mut buffer = [0; 8192];
            loop {
                let read = file.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                hash.update(&buffer[..read]);
            }
            files.insert(
                entry.path().strip_prefix(root)?.to_path_buf(),
                hash.finalize().into(),
            );
        }
    }
    Ok(files)
}

// Observe actual writes and journal bytes, independently of asynchronous SST maintenance.
#[test]
fn reads_and_exact_replay_do_not_write_partitions_or_journal() -> TestResult {
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy())?;
    let asset = asset();
    let target = target(&asset);
    let record = admit(record::Body::Asset(asset.clone()));
    store.save_asset(&record, None, "admin", 1)?;
    store.diagnostic_database().persist()?;
    let mut taps = Vec::new();
    for partition in coordinode_storage::engine::partition::Partition::all() {
        let (tap, _) = store
            .diagnostic_database()
            .engine()
            .tap_writes(*partition)?;
        taps.push(tap);
    }
    let before = journal(directory.path())?;
    let syncs = store.diagnostic_database().engine().journal_syncs();
    let usage = store.usage()?;
    for _ in 0..2 {
        store.asset(target)?;
        store.save_asset(&record, Some(1), "admin", 2)?;
    }
    for tap in &taps {
        assert_eq!(
            tap.take(),
            coordinode_storage::engine::tap::Tapped::Keys(Vec::new()),
            "unexpected {:?} write",
            tap.partition()
        );
    }
    assert_eq!(store.diagnostic_database().engine().journal_syncs(), syncs);
    assert!(!before.is_empty(), "the fixture must use a real journal");
    assert_eq!(journal(directory.path())?, before);
    assert_eq!(store.usage()?, usage);
    let mut edited = asset;
    edited.intended[0].field = Some(text_field("name", "meaningful-change"));
    store.save_asset(&admit(record::Body::Asset(edited)), Some(1), "admin", 3)?;
    assert!(
        taps.iter()
            .any(|tap| tap.take() != coordinode_storage::engine::tap::Tapped::Keys(Vec::new())),
        "the write observer must detect an accepted edit"
    );
    assert_ne!(journal(directory.path())?, before);
    Ok(())
}
