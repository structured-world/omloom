//! Which resource an importer's configuration means by a key local to its reports.
//! A mapping is accepted once and then followed: a later report under the same key
//! reaches the same resource, and nothing else about the report can redirect it.
use super::*;
use crate::disk::table::{Column, Table, Type, table};

const SOURCE: Column = Column::new("source", Type::Text).required();
/// What the source is called since a correction renamed it. Its identity keeps the
/// name it was accepted under.
const LABEL: Column = Column::new("label", Type::Text);
/// Whose configuration this is; held by the mapping of the host itself.
const IMPORTER: Column = Column::new("importer", Type::Text);
/// The source under which this mapping's observations are kept as evidence.
pub(super) const EVIDENCE_SOURCE: Column = Column::new("evidence_source", Type::Text);
const OBSERVED_AT: Column = Column::new("observed_at", Type::Int).required();
/// Recognises the same fields in a later report.
const DIGEST: Column = Column::new("digest", Type::Bytes).required();
const BOOT_BASIS: Column = Column::new("boot_basis", Type::Text).required();
/// A container also names the mapping its source reported the workload under, and
/// the workload it meant, so that removing the container releases exactly that one.
const WORKLOAD_MAPPING: Column = Column::new("workload_mapping", Type::Text);
const WORKLOAD_ID: Column = Column::new("workload_id", Type::Text);
const WORKLOAD_INCARNATION: Column = Column::new("workload_incarnation", Type::Text);

pub(in crate::disk) static HOST_MAPPING: Table = table!(
    "OmHostMapping",
    "mapping_id",
    |_| Ok(Class::Inventory),
    &[
        stored::ASSET_ID.indexed(),
        stored::INCARNATION,
        SOURCE,
        LABEL,
        IMPORTER,
        EVIDENCE_SOURCE,
        OBSERVED_AT,
        DIGEST,
        BOOT_BASIS,
        WORKLOAD_MAPPING,
        WORKLOAD_ID,
        WORKLOAD_INCARNATION,
    ],
);

pub(super) fn mapping(actor: &str, source: &str, basis: &str, key: &str) -> String {
    // Source names select independent import configurations, not cosmetic
    // labels. Equal unauthenticated source evidence cannot merge configurations.
    let mut hash = Sha256::new();
    for part in [actor, source, basis, key] {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    base16ct::lower::encode_string(&hash.finalize())
}

pub(super) fn manual_mapping(actor: &str, source: &str, target: AssetRef) -> String {
    // Current manually confirmed source custody, not a permanent subject claim
    // or a per-package record. Every anonymous package must supply the target.
    mapping(
        actor,
        source,
        &target.incarnation.to_string(),
        &asset_key(target),
    )
}

pub(super) fn selected_mapping(
    actor: &str,
    request: &api::HostImport,
    selected: &api::HostSelection,
) -> Result<String> {
    let report = request.report.as_deref().ok_or(Error::Invalid)?;
    if report.source_basis.is_empty() {
        Ok(manual_mapping(
            actor,
            &request.source,
            parse_target(selected.target.as_ref())?,
        ))
    } else {
        Ok(mapping(
            actor,
            &request.source,
            &report.source_basis,
            &selected.key,
        ))
    }
}

/// Refuses what cannot be the reference of a source before it is looked up.
pub(super) fn source_ref(reference: &str) -> Result<()> {
    if reference.len() != 64 || !reference.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::Invalid);
    }
    Ok(())
}

/// What one accepted report says about a mapping.
pub(in crate::disk::workspace) fn checkpoint(
    target: AssetRef,
    source: &str,
    digest: Vec<u8>,
    observed: u64,
    boot: &str,
) -> Result<Properties> {
    let mut row = stored::resource_props(target);
    row.extend(props([
        (SOURCE.name, text(source)),
        (OBSERVED_AT.name, int(observed)?),
        (DIGEST.name, Value::Binary(digest)),
        (BOOT_BASIS.name, text(boot)),
    ]));
    Ok(row)
}

pub(super) fn set_importer(row: &mut Properties, importer: &str) {
    row.insert(IMPORTER.name.into(), text(importer));
}

/// Names the source for people, when that differs from the name that identifies it.
pub(in crate::disk::workspace) fn set_label(row: &mut Properties, label: &str) -> Result<()> {
    if label == string(row, SOURCE.name)? {
        row.remove(LABEL.name);
    } else {
        row.insert(LABEL.name.into(), text(label));
    }
    Ok(())
}

pub(super) fn set_workload(row: &mut Properties, mapping: &str, workload: AssetRef) {
    row.extend(props([
        (WORKLOAD_MAPPING.name, text(mapping)),
        (WORKLOAD_ID.name, text(workload.asset.to_string())),
        (
            WORKLOAD_INCARNATION.name,
            text(workload.incarnation.to_string()),
        ),
    ]));
}

pub(super) fn keep_workload(row: &mut Properties, prior: &Properties) {
    for column in [WORKLOAD_MAPPING, WORKLOAD_ID, WORKLOAD_INCARNATION] {
        if let Some(value) = prior.get(column.name) {
            row.insert(column.name.into(), value.clone());
        }
    }
}

pub(in crate::disk::workspace) fn label(row: &Properties) -> Result<&str> {
    row.get(LABEL.name)
        .or_else(|| row.get(SOURCE.name))
        .and_then(Value::as_str)
        .ok_or(Error::Corrupt)
}

/// Only the host's own mapping stands for a source that can be read again.
pub(super) fn importer(row: &Properties) -> Option<&str> {
    row.get(IMPORTER.name).and_then(Value::as_str)
}

impl Tx<'_> {
    pub(super) fn put_host_mapping(
        &mut self,
        context: &Context,
        key: &str,
        target: AssetRef,
        kind: wire::AssetKind,
        data: Properties,
        old: Option<&Properties>,
    ) -> Result<()> {
        if old.is_none()
            && matches!(kind, wire::AssetKind::Workload | wire::AssetKind::Container)
            && !context.field(target, kind as i32, "identity_evidence", true)
        {
            return Err(Error::Denied);
        }
        if kind == wire::AssetKind::Workload && old.is_none() {
            let rows = self.raw(
                "MATCH (n:OmHostMapping {asset_id:$asset}) RETURN count(n) AS count",
                HashMap::from([("asset".into(), text(asset_key(target)))]),
            )?;
            if number(rows.first().ok_or(Error::Corrupt)?, "count")? >= MAX_CHILDREN as u64 {
                return Err(Error::Limit);
            }
        }
        self.save_against(&HOST_MAPPING, key, data, old)?;
        Ok(())
    }

    /// Every mapping to one resource.
    pub(in crate::disk::workspace) fn host_mappings(
        &self,
        target: AssetRef,
        limit: usize,
    ) -> Result<Vec<Properties>> {
        let rows = self.find_by(
            &HOST_MAPPING,
            &stored::ASSET_ID.indexed(),
            asset_key(target),
        )?;
        if rows.len() > limit {
            return Err(Error::Limit);
        }
        Ok(rows)
    }

    /// The mappings that exist among the given ones, which one report bounds.
    pub(super) fn host_mappings_by_id(
        &self,
        keys: impl IntoIterator<Item = String>,
    ) -> Result<BTreeMap<String, Properties>> {
        let keys: Vec<_> = keys.into_iter().map(text).collect();
        debug_assert!(keys.len() <= MAX_IMPORT);
        self.query(
            "UNWIND $keys AS key MATCH (n:OmHostMapping {mapping_id:key}) RETURN properties(n) AS p LIMIT 129",
            params([("keys", Value::Array(keys))]),
        )?
        .into_iter()
        .map(|row| Ok((string(&row, HOST_MAPPING.key)?, row)))
        .collect()
    }

    /// Forgets how every source meant a resource that is going away.
    pub(in crate::disk::workspace) fn retire_host_mappings(
        &mut self,
        target: AssetRef,
    ) -> Result<()> {
        for row in self.host_mappings(target, MAX_CHILDREN)? {
            let key = string(&row, HOST_MAPPING.key)?;
            if importer(&row).is_some() {
                self.retire_source_recreations(&key)?;
            }
            if let Some(reported) = row.get(WORKLOAD_MAPPING.name).and_then(Value::as_str) {
                let workload = AssetRef {
                    asset: string(&row, WORKLOAD_ID.name)?
                        .parse()
                        .map_err(|_| Error::Corrupt)?,
                    incarnation: string(&row, WORKLOAD_INCARNATION.name)?
                        .parse()
                        .map_err(|_| Error::Corrupt)?,
                };
                self.retire_workload_mapping(reported, workload)?;
            }
            self.remove_against(&HOST_MAPPING, &key, &row)?;
        }
        Ok(())
    }

    /// Releases the key a removed container was reported under for its workload,
    /// unless the key means another workload by now.
    fn retire_workload_mapping(&mut self, key: &str, workload: AssetRef) -> Result<()> {
        let Some(row) = self.find(&HOST_MAPPING, key)? else {
            return Ok(());
        };
        if stored::resource(&row)? != workload {
            return Ok(());
        }
        if let Some(source) = row.get(EVIDENCE_SOURCE.name).and_then(Value::as_str) {
            for (id, claim) in self.evidence(workload.asset)?.iter() {
                if claim.layer == evidence::Layer::Observed && claim.source == source {
                    self.remove_claim(id, claim)?;
                }
            }
        }
        self.remove_against(&HOST_MAPPING, key, &row)
    }
}
