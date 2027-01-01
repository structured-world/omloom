//! What sources say about a resource, beside what was accepted for it. A claim
//! and the window it was seen in are separate records under one identity, so that
//! seeing the same value again rewrites only the small window.
use super::{
    Error, MAX_CHILDREN, Properties, Result, Tx, hex, int, number, params, props,
    stored::{self, ASSET_ID, INCARNATION},
    string,
    table::{Column, Table, Type, table},
    text, value,
    workspace::host_identity::matching,
};
use crate::Class;
use coordinode_core::graph::types::Value;
use omloom_contracts::{
    ids::{AssetId, AssetRef},
    wire,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

pub(in crate::disk) static SOURCE_CLAIM: Table = table!(
    "OmSourceClaim",
    "claim_id",
    |_| Ok(Class::Evidence),
    &[
        ASSET_ID.indexed(),
        Column::new("layer", Type::Text).required(),
        Column::new("source", Type::Text).required(),
        value::FIELD,
        value::TEXT,
        value::INTEGER,
        value::FLAG,
        value::EQUIPMENT,
        // Finds resources a source describes alike; present on comparable values.
        Column::new("descriptor", Type::Text).indexed(),
    ],
);

/// When the claim under the same identity was last seen, and by which run.
pub(in crate::disk) static CLAIM_FRESHNESS: Table = table!(
    "OmClaimFreshness",
    "claim_id",
    |_| Ok(Class::Evidence),
    &[
        ASSET_ID.indexed(),
        Column::new("observed_at", Type::Int).required(),
        Column::new("valid_until", Type::Int).required(),
        Column::new("source_revision", Type::Text),
        Column::new("scan_id", Type::Text),
    ],
);

/// The object of a connection a resource was adopted from. It outlives the
/// resource, so that the same object is never adopted a second time unnoticed.
pub(in crate::disk) static SOURCE_MAPPING: Table = table!(
    "OmSourceMapping",
    "object_key",
    |row| Ok(if row.get("retired") == Some(&Value::Bool(true)) {
        Class::Checkpoint
    } else {
        Class::Inventory
    }),
    &[
        ASSET_ID.indexed(),
        INCARNATION,
        Column::new("connection", Type::Text).required(),
        Column::new("object_kind", Type::Text).required(),
        Column::new("object_id", Type::Text).required(),
        // What the source gave to tell this life of the object from another.
        Column::new("lifetime", Type::Text).required(),
        Column::new("retired", Type::Flag),
    ],
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::disk) enum Layer {
    Observed,
    Imported,
}

impl Layer {
    pub(in crate::disk) const fn name(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::Imported => "imported",
        }
    }
    fn of(claim: &Properties) -> Result<Self> {
        match claim.get("layer").and_then(Value::as_str) {
            Some("observed") => Ok(Self::Observed),
            Some("imported") => Ok(Self::Imported),
            _ => Err(Error::Corrupt),
        }
    }
}

pub(in crate::disk) fn claim_id(asset: AssetId, layer: Layer, source: &str, field: &str) -> String {
    format!("{asset}/{}/{source}/{field}", layer.name())
}

/// One source's value with the window it holds for.
pub(in crate::disk) struct Claim {
    pub(in crate::disk) layer: Layer,
    pub(in crate::disk) source: String,
    pub(in crate::disk) field: String,
    row: Properties,
    window: Properties,
}

impl Claim {
    /// Joins a claim to its window. They are written together, so one without the
    /// other is damage, not a claim of unknown age.
    pub(in crate::disk) fn new(row: Properties, window: Option<Properties>) -> Result<Self> {
        Ok(Self {
            layer: Layer::of(&row)?,
            source: string(&row, "source")?,
            field: string(&row, value::FIELD.name)?,
            row,
            window: window.ok_or(Error::Corrupt)?,
        })
    }
    pub(in crate::disk) fn value(&self) -> Result<wire::Field> {
        value::read(&self.row)
    }
    pub(in crate::disk) fn observed_at(&self) -> Result<u64> {
        number(&self.window, "observed_at")
    }
    pub(in crate::disk) fn valid_until(&self) -> Result<u64> {
        number(&self.window, "valid_until")
    }
    pub(in crate::disk) fn source_revision(&self) -> Option<&str> {
        self.window.get("source_revision").and_then(Value::as_str)
    }
    pub(in crate::disk) fn scan_id(&self) -> Option<&str> {
        self.window.get("scan_id").and_then(Value::as_str)
    }
}

/// Everything sources currently say about one resource, by claim identity.
#[derive(Default)]
pub(in crate::disk) struct Evidence(BTreeMap<String, Claim>);

/// Source revision, scan, and the two ends of an evidence window.
type Window<'a> = (Option<&'a str>, Option<&'a str>, u64, u64);

impl Evidence {
    pub(in crate::disk) fn iter(&self) -> impl Iterator<Item = (&str, &Claim)> {
        self.0.iter().map(|(id, claim)| (id.as_str(), claim))
    }

    pub(in crate::disk) fn get(&self, id: &str) -> Option<&Claim> {
        self.0.get(id)
    }

    /// Checks that the resource stays within its evidence limits once `asset` is
    /// recorded on top of what is stored.
    pub(in crate::disk) fn admit(&self, asset: &wire::Asset) -> Result<()> {
        let mut claims: BTreeMap<(&str, &str, &str), Window<'_>> = BTreeMap::new();
        for claim in self.0.values() {
            claims.insert(
                (claim.layer.name(), &claim.source, &claim.field),
                (
                    claim.source_revision(),
                    claim.scan_id(),
                    claim.observed_at()?,
                    claim.valid_until()?,
                ),
            );
        }
        for (layer, observations) in [
            (Layer::Imported, &asset.imported),
            (Layer::Observed, &asset.observed),
        ] {
            for observation in observations {
                let evidence = observation.evidence.as_ref().ok_or(Error::Invalid)?;
                for field in &evidence.fields {
                    claims.insert(
                        (layer.name(), &evidence.source_id, &field.name),
                        (
                            evidence.source_revision.as_deref(),
                            observation.scan_id.as_deref(),
                            evidence.observed_at_ms,
                            evidence.valid_until_ms,
                        ),
                    );
                }
            }
        }
        if claims.len() * 2 + asset.intended.len() + asset.sources.len() > MAX_CHILDREN {
            return Err(Error::Limit);
        }
        let mut per_source = BTreeMap::new();
        let mut groups = BTreeSet::new();
        for ((layer, source, _), window) in claims {
            let count = per_source.entry((layer, source)).or_insert(0usize);
            *count += 1;
            if *count > 256 {
                return Err(Error::Limit);
            }
            groups.insert((layer, source, window));
        }
        for layer in [Layer::Observed.name(), Layer::Imported.name()] {
            if per_source.keys().filter(|(l, _)| *l == layer).count() > 32
                || groups.iter().filter(|(l, _, _)| *l == layer).count() > 256
            {
                return Err(Error::Limit);
            }
        }
        Ok(())
    }

    /// The claims of one layer, those of one source and window together. A field
    /// the caller does not ask for is never decoded.
    pub(in crate::disk) fn observations(
        &self,
        layer: Layer,
        include: impl Fn(&str) -> bool,
    ) -> Result<Vec<wire::Observation>> {
        let mut groups: BTreeMap<(&str, Window<'_>), Vec<wire::Field>> = BTreeMap::new();
        for claim in self.0.values() {
            if claim.layer != layer || !include(&claim.field) {
                continue;
            }
            let window = (
                claim.source_revision(),
                claim.scan_id(),
                claim.observed_at()?,
                claim.valid_until()?,
            );
            groups
                .entry((&claim.source, window))
                .or_default()
                .push(claim.value()?);
        }
        Ok(groups
            .into_iter()
            .map(
                |((source, (revision, scan, observed, valid)), fields)| wire::Observation {
                    scan_id: scan.map(str::to_owned),
                    evidence: Some(wire::Evidence {
                        source_id: source.to_owned(),
                        source_revision: revision.map(str::to_owned),
                        observed_at_ms: observed,
                        valid_until_ms: valid,
                        fields,
                    }),
                },
            )
            .collect())
    }
}

/// Identifies an object of a connection across the installation.
pub(in crate::disk) fn object_key(connection: &str, object: &wire::SourceObject) -> String {
    format!(
        "{connection}/{}/{}",
        hex(object.object_kind.as_bytes()),
        hex(object.object_id.as_bytes())
    )
}

pub(in crate::disk) fn source_identity(mapping: &Properties) -> Result<wire::SourceIdentity> {
    Ok(wire::SourceIdentity {
        connection_id: string(mapping, "connection")?,
        object: Some(wire::SourceObject {
            object_kind: string(mapping, "object_kind")?,
            object_id: string(mapping, "object_id")?,
            incarnation_evidence: Some(string(mapping, "lifetime")?),
        }),
    })
}

impl Tx<'_> {
    pub(in crate::disk) fn evidence(&self, asset: AssetId) -> Result<Evidence> {
        let owner = ASSET_ID.indexed();
        let mut windows = self
            .find_by(&CLAIM_FRESHNESS, &owner, asset.to_string())?
            .into_iter()
            .map(|row| Ok((string(&row, CLAIM_FRESHNESS.key)?, row)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut claims = BTreeMap::new();
        for row in self.find_by(&SOURCE_CLAIM, &owner, asset.to_string())? {
            let id = string(&row, SOURCE_CLAIM.key)?;
            let claim = Claim::new(row, windows.remove(&id))?;
            claims.insert(id, claim);
        }
        if !windows.is_empty() {
            return Err(Error::Corrupt);
        }
        Ok(Evidence(claims))
    }

    /// Records what sources reported on top of `known`, the evidence read in this
    /// transaction. `false` means all of it was already stored.
    pub(in crate::disk) fn record_observations(
        &mut self,
        asset: AssetId,
        kind: i32,
        layer: Layer,
        observations: &[wire::Observation],
        kind_changed: bool,
        known: &Evidence,
    ) -> Result<bool> {
        let mut changed_any = false;
        for observation in observations {
            let evidence = observation.evidence.as_ref().ok_or(Error::Invalid)?;
            for field in &evidence.fields {
                let id = claim_id(asset, layer, &evidence.source_id, &field.name);
                let previous = known.get(&id);
                let changed = match previous {
                    Some(claim) => !value::matches(field, &claim.row)?,
                    None => true,
                };
                self.validate_equipment_change(kind, field, kind_changed || changed)?;
                if changed {
                    let mut row = value::properties(field)?;
                    row.extend(props([
                        (ASSET_ID.name, text(asset.to_string())),
                        ("layer", text(layer.name())),
                        ("source", text(&evidence.source_id)),
                    ]));
                    if matching::subject_kind(kind)
                        && let Some(descriptor) = matching::descriptor(field)
                    {
                        row.insert("descriptor".into(), text(descriptor));
                    }
                    changed_any |= self.save_against(
                        &SOURCE_CLAIM,
                        &id,
                        row,
                        previous.map(|claim| &claim.row),
                    )?;
                }
                let mut window = props([
                    (ASSET_ID.name, text(asset.to_string())),
                    ("observed_at", int(evidence.observed_at_ms)?),
                    ("valid_until", int(evidence.valid_until_ms)?),
                ]);
                for (name, value) in [
                    ("source_revision", &evidence.source_revision),
                    ("scan_id", &observation.scan_id),
                ] {
                    if let Some(value) = value {
                        window.insert(name.into(), text(value));
                    }
                }
                changed_any |= self.save_against(
                    &CLAIM_FRESHNESS,
                    &id,
                    window,
                    previous.map(|claim| &claim.window),
                )?;
            }
        }
        Ok(changed_any)
    }

    pub(in crate::disk) fn remove_claim(&mut self, id: &str, claim: &Claim) -> Result<()> {
        self.remove_against(&CLAIM_FRESHNESS, id, &claim.window)?;
        self.remove_against(&SOURCE_CLAIM, id, &claim.row)
    }

    /// Attributes a claim to another resource as it is, window included.
    pub(in crate::disk) fn move_claim(
        &mut self,
        id: &str,
        claim: &Claim,
        to: AssetId,
    ) -> Result<()> {
        let next = claim_id(to, claim.layer, &claim.source, &claim.field);
        self.remove_claim(id, claim)?;
        for (table, row) in [
            (&SOURCE_CLAIM, &claim.row),
            (&CLAIM_FRESHNESS, &claim.window),
        ] {
            let mut row = row.clone();
            row.insert(ASSET_ID.name.into(), text(to.to_string()));
            self.save_against(table, &next, row, None)?;
        }
        Ok(())
    }

    pub(in crate::disk) fn source_mappings(&self, asset: AssetId) -> Result<Vec<Properties>> {
        self.find_by(&SOURCE_MAPPING, &ASSET_ID.indexed(), asset.to_string())
    }

    /// Makes the source objects of a resource exactly `sources`. `false` means they
    /// already were.
    pub(in crate::disk) fn replace_source_mappings(
        &mut self,
        target: AssetRef,
        sources: &[wire::SourceIdentity],
    ) -> Result<bool> {
        let mut prior = self
            .source_mappings(target.asset)?
            .into_iter()
            .map(|row| Ok((string(&row, SOURCE_MAPPING.key)?, row)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut kept = BTreeSet::new();
        let mut changed = false;
        for source in sources {
            let object = source.object.as_ref().ok_or(Error::Invalid)?;
            let key = object_key(&source.connection_id, object);
            let lifetime = object.incarnation_evidence.as_ref().ok_or(Error::Invalid)?;
            if let Some(previous) = prior.get(&key) {
                if string(previous, "lifetime")? != *lifetime {
                    return Err(Error::Conflict);
                }
                kept.insert(key);
                continue;
            }
            if self.find(&SOURCE_MAPPING, &key)?.is_some() {
                return Err(Error::Conflict);
            }
            let mut row = stored::resource_props(target);
            row.extend(props([
                ("connection", text(&source.connection_id)),
                ("object_kind", text(&object.object_kind)),
                ("object_id", text(&object.object_id)),
                ("lifetime", text(lifetime)),
            ]));
            changed |= self.save_against(&SOURCE_MAPPING, &key, row, None)?;
        }
        prior.retain(|key, _| !kept.contains(key));
        for (key, row) in &prior {
            self.remove_against(&SOURCE_MAPPING, key, row)?;
            changed = true;
        }
        Ok(changed)
    }

    /// Drops what sources said about a resource that leaves the inventory and keeps
    /// which of their objects it was.
    pub(in crate::disk) fn retire_evidence(&mut self, asset: AssetId) -> Result<()> {
        for (id, claim) in &self.evidence(asset)?.0 {
            self.remove_claim(id, claim)?;
        }
        for old in self.source_mappings(asset)? {
            let mut row = old.clone();
            row.insert("retired".into(), Value::Bool(true));
            self.save_against(
                &SOURCE_MAPPING,
                &string(&old, SOURCE_MAPPING.key)?,
                row,
                Some(&old),
            )?;
        }
        Ok(())
    }

    /// Claims of chosen observed fields, each asked for by resource and field name.
    /// More than `limit` of them is refused instead of being cut short.
    pub(in crate::disk) fn observed_selected(
        &self,
        wanted: &BTreeSet<(String, String)>,
        limit: usize,
    ) -> Result<Vec<(String, Claim)>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let lookups = wanted
            .iter()
            .map(|(asset, field)| {
                Value::Map(props([("asset", text(asset)), ("field", text(field))]))
            })
            .collect();
        let rows = self.query(
            "UNWIND $lookups AS lookup MATCH (n:OmSourceClaim {asset_id:lookup.asset}) WHERE n.layer=$layer AND n.field=lookup.field RETURN properties(n) AS p LIMIT $limit",
            params([
                ("lookups", Value::Array(lookups)),
                ("layer", text(Layer::Observed.name())),
                ("limit", int(limit as u64 + 1)?),
            ]),
        )?;
        if rows.len() > limit {
            return Err(Error::Limit);
        }
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let ids = rows
            .iter()
            .map(|row| string(row, SOURCE_CLAIM.key).map(text))
            .collect::<Result<_>>()?;
        let mut windows = self
            .query(
                "UNWIND $ids AS id MATCH (n:OmClaimFreshness {claim_id:id}) RETURN properties(n) AS p",
                params([("ids", Value::Array(ids))]),
            )?
            .into_iter()
            .map(|row| Ok((string(&row, CLAIM_FRESHNESS.key)?, row)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        rows.into_iter()
            .map(|row| {
                let window = windows.remove(&string(&row, SOURCE_CLAIM.key)?);
                Ok((string(&row, ASSET_ID.name)?, Claim::new(row, window)?))
            })
            .collect()
    }
}
