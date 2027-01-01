//! What each source currently reports about a resource's network. A fact and the
//! window it was last seen in are separate records under one identity: seeing the
//! same value again rewrites only the small window, never the value.
use super::{
    source_layout::Family,
    stored::{ASSET_ID, INCARNATION},
    table::{Column, Table, Type, table},
    *,
};
#[cfg(test)]
mod tests;

pub(super) const MAX_SOURCES: usize = 8;
pub(super) const MAX_FACTS: usize = 2048;
pub(super) const MAX_BYTES: usize = 256 * 1024;

const SOURCE_ID: Column = Column::new("source_id", Type::Text).required();
const SOURCE: Column = Column::new("source", Type::Text).required();
/// The accepted native object behind a source; absent for one entered by hand.
const BINDING: Column = Column::new("binding", Type::Text);
/// Shares its label with a native source it could not be attributed to.
const UNRESOLVED: Column = Column::new("unresolved", Type::Flag);
const OBSERVED_AT: Column = Column::new("observed_at", Type::Int).required();
const FACT_COUNT: Column = Column::new("fact_count", Type::Int).required();
const DIGEST: Column = Column::new("digest", Type::Bytes).required();
const PAYLOAD: Column = Column::new("payload", Type::Bytes).required();
const SERVICE_ID: Column = Column::new("service_id", Type::Text).required();

pub(super) static ADDRESS_SOURCE: Table = table!(
    "OmAddressSource",
    "source_id",
    |_| Ok(Class::Inventory),
    &[
        ASSET_ID.indexed(),
        INCARNATION,
        SOURCE,
        BINDING,
        UNRESOLVED,
        OBSERVED_AT,
        FACT_COUNT,
        DIGEST,
        Column::new("complete", Type::Flag).required(),
    ],
);

pub(super) static NETWORK_SOURCE: Table = table!(
    "OmNetworkSource",
    "source_id",
    |_| Ok(Class::Inventory),
    &[
        ASSET_ID.indexed(),
        INCARNATION,
        SOURCE,
        BINDING,
        UNRESOLVED,
        OBSERVED_AT,
        FACT_COUNT,
        DIGEST,
        Column::new("fact_bytes", Type::Int).required(),
    ],
);

/// How far a network source looked. Apart from the source, whose checkpoint moves
/// with every run while this seldom changes.
pub(super) static NETWORK_COVERAGE: Table = table!(
    "OmNetworkCoverage",
    "source_id",
    |_| Ok(Class::Inventory),
    &[PAYLOAD],
);

pub(super) static ADDRESS: Table = table!(
    "OmInterfaceAddress",
    "fact_id",
    |_| Ok(Class::Inventory),
    &[
        SOURCE_ID.indexed(),
        // The interface, so that a listing finds its addresses without their sources.
        ASSET_ID.indexed(),
        INCARNATION,
        PAYLOAD,
    ],
);

pub(super) static SOCKET: Table = table!(
    "OmNetworkSocket",
    "fact_id",
    |_| Ok(Class::Inventory),
    &[
        SOURCE_ID.indexed(),
        // The installation that reported it, not the service that listens.
        ASSET_ID,
        INCARNATION,
        SERVICE_ID.indexed(),
        PAYLOAD,
    ],
);

pub(super) static ROUTE: Table = table!(
    "OmNetworkRoute",
    "fact_id",
    |_| Ok(Class::Inventory),
    &[SOURCE_ID.indexed(), PAYLOAD],
);

pub(super) static RULE: Table = table!(
    "OmNetworkRule",
    "fact_id",
    |_| Ok(Class::Inventory),
    &[SOURCE_ID.indexed(), PAYLOAD],
);

pub(super) static POLICY: Table = table!(
    "OmNetworkPolicy",
    "fact_id",
    |_| Ok(Class::Inventory),
    &[SOURCE_ID.indexed(), PAYLOAD],
);

/// When the fact under the same identity was last seen, and in which boot.
pub(super) static FACT_FRESHNESS: Table = table!(
    "OmFactFreshness",
    "fact_id",
    |_| Ok(Class::Inventory),
    &[OBSERVED_AT, Column::new("basis", Type::Text)],
);

pub(super) fn digest(value: &[u8]) -> String {
    base16ct::lower::encode_string(&Sha256::digest(value))
}
pub(super) fn source_key(parent: &str, source: &str) -> String {
    digest(format!("{parent}/{source}").as_bytes())
}
/// Unique across the families, which share one type for their windows.
pub(super) fn fact_id(table: &Table, source: &str, identity: &str) -> String {
    digest(format!("{}/{source}/{identity}", table.label).as_bytes())
}

/// What a source holds after it was read again.
pub(super) struct Held {
    pub count: usize,
    pub bytes: usize,
}

impl Tx<'_> {
    pub(in crate::disk) fn retire_current_facts(&mut self, target: AssetRef) -> Result<()> {
        for row in self.fact_rows(&super::host_identity::parent(target), 32)? {
            self.delete(&string(&row, "key")?)?;
        }
        for row in self.fact_rows(
            &format!("{}/host-mappings", asset_key(target)),
            MAX_CHILDREN,
        )? {
            let key = string(&row, "key")?;
            if row.contains_key("caller") {
                self.retire_source_recreations(&key)?;
            }
            if let Some(alias) = row.get("owner").and_then(Value::as_str) {
                self.retire_instance_workload_mapping(alias)?;
            }
            self.delete(&key)?;
        }
        if self.resource(target.asset)?.is_some_and(|row| {
            row.get("kind").and_then(Value::as_int)
                == Some(wire::AssetKind::SoftwareInstallation as i64)
        }) {
            self.retire_runtime_recreations(target)?;
        }
        for family in [Family::Network, Family::Addresses] {
            for source in self.current_sources(family, target)? {
                let id = string(&source, SOURCE_ID.name)?;
                for table in family.facts() {
                    for row in self.current_facts(table, &id, family.limit())? {
                        self.remove_fact(table, &row)?;
                    }
                }
                if family == Family::Network {
                    self.remove(&NETWORK_COVERAGE, &id)?;
                }
                self.remove_against(family.sources(), &id, &source)?;
            }
        }
        // A service goes while the installation that reported its sockets stays.
        for row in self.find_by(&SOCKET, &SERVICE_ID.indexed(), target.asset.to_string())? {
            let id = string(&row, SOURCE_ID.name)?;
            let source = self.find(&NETWORK_SOURCE, &id)?.ok_or(Error::Corrupt)?;
            let count = number(&source, FACT_COUNT.name)?
                .checked_sub(1)
                .ok_or(Error::Corrupt)?;
            let bytes = number(&source, "fact_bytes")?
                .checked_sub(binary(&row, PAYLOAD.name)?.len() as u64)
                .ok_or(Error::Corrupt)?;
            self.amend(
                &NETWORK_SOURCE,
                &id,
                &source,
                props([(FACT_COUNT.name, int(count)?), ("fact_bytes", int(bytes)?)]),
            )?;
            self.remove_fact(&SOCKET, &row)?;
        }
        Ok(())
    }

    /// The sources reporting about this life of a resource, in one stable order.
    pub(super) fn current_sources(
        &self,
        family: Family,
        target: AssetRef,
    ) -> Result<Vec<Properties>> {
        let mut rows = self.find_by(
            family.sources(),
            &ASSET_ID.indexed(),
            target.asset.to_string(),
        )?;
        let incarnation = text(target.incarnation.to_string());
        rows.retain(|row| row.get(INCARNATION.name) == Some(&incarnation));
        if rows.len() > MAX_SOURCES {
            return Err(Error::Limit);
        }
        rows.sort_unstable_by(|a, b| by_text(a, b, SOURCE_ID.name));
        Ok(rows)
    }

    /// The facts of one source, in one stable order.
    pub(super) fn current_facts(
        &self,
        table: &Table,
        source: &str,
        limit: usize,
    ) -> Result<Vec<Properties>> {
        let mut rows = self.find_by(table, &SOURCE_ID.indexed(), source)?;
        if rows.len() > limit {
            return Err(Error::Limit);
        }
        rows.sort_unstable_by(|a, b| by_text(a, b, "fact_id"));
        Ok(rows)
    }

    pub(super) fn service_sockets(
        &self,
        service: AssetRef,
        source: &str,
    ) -> Result<Vec<Properties>> {
        let mut rows = self.find_by(&SOCKET, &SERVICE_ID.indexed(), service.asset.to_string())?;
        let source = text(source);
        rows.retain(|row| row.get(SOURCE_ID.name) == Some(&source));
        rows.sort_unstable_by(|a, b| by_text(a, b, "fact_id"));
        Ok(rows)
    }

    fn remove_fact(&mut self, table: &'static Table, row: &Properties) -> Result<()> {
        let id = string(row, "fact_id")?;
        self.remove(&FACT_FRESHNESS, &id)?;
        self.remove_against(table, &id, row)
    }

    pub(super) fn fact_rows(&self, parent: &str, limit: usize) -> Result<Vec<Properties>> {
        let rows = self.query(
            "MATCH (n:OmRow {parent:$parent}) RETURN properties(n) AS p LIMIT $limit",
            params([
                ("parent", text(parent)),
                ("limit", int((limit + 1) as u64)?),
            ]),
        )?;
        if rows.len() > limit {
            return Err(Error::Limit);
        }
        Ok(rows)
    }

    /// The window of every given fact, by its identity. They are written together,
    /// so a fact without one is damage, not a fact of unknown age.
    pub(super) fn fact_windows(&self, rows: &[Properties]) -> Result<BTreeMap<String, Properties>> {
        if rows.is_empty() {
            return Ok(BTreeMap::new());
        }
        let ids = rows
            .iter()
            .map(|row| row.get("fact_id").cloned().ok_or(Error::Corrupt))
            .collect::<Result<Vec<_>>>()?;
        let windows = self.query(
            "UNWIND $ids AS id MATCH (n:OmFactFreshness {fact_id:id}) RETURN properties(n) AS p LIMIT 2049",
            params([("ids", Value::Array(ids))]),
        )?;
        if windows.len() != rows.len() {
            return Err(Error::Corrupt);
        }
        windows
            .into_iter()
            .map(|row| Ok((string(&row, "fact_id")?, row)))
            .collect()
    }

    /// Takes what a source reports now, by the identity of each fact within it. A
    /// complete report also removes what it no longer names.
    pub(super) fn replace_facts(
        &mut self,
        table: &'static Table,
        source: &str,
        facts: BTreeMap<String, Properties>,
        complete: bool,
        (observed, basis): (u64, Option<&str>),
        limit: usize,
    ) -> Result<Held> {
        let prior = self.current_facts(table, source, limit)?;
        let windows = self.fact_windows(&prior)?;
        let mut left: BTreeMap<_, _> = prior
            .into_iter()
            .map(|row| Ok((string(&row, "fact_id")?, row)))
            .collect::<Result<_>>()?;
        let mut held = Held { count: 0, bytes: 0 };
        for (identity, mut data) in facts {
            let id = fact_id(table, source, &identity);
            data.insert(SOURCE_ID.name.into(), text(source));
            held.count += 1;
            held.bytes += binary(&data, PAYLOAD.name)?.len();
            self.save_against(table, &id, data, left.remove(&id).as_ref())?;
            let mut window = props([(OBSERVED_AT.name, int(observed)?)]);
            if let Some(basis) = basis {
                window.insert("basis".into(), text(basis));
            }
            self.save_against(&FACT_FRESHNESS, &id, window, windows.get(&id))?;
        }
        for (id, row) in left {
            if complete {
                let window = windows.get(&id).ok_or(Error::Corrupt)?;
                self.remove_against(&FACT_FRESHNESS, &id, window)?;
                self.remove_against(table, &id, &row)?;
            } else {
                held.count += 1;
                held.bytes += binary(&row, PAYLOAD.name)?.len();
            }
        }
        if held.count > limit {
            return Err(Error::Limit);
        }
        Ok(held)
    }
}

fn by_text(a: &Properties, b: &Properties, name: &str) -> std::cmp::Ordering {
    a.get(name)
        .and_then(Value::as_str)
        .cmp(&b.get(name).and_then(Value::as_str))
}
