//! Reading and writing typed records inside one installation transaction. Every
//! change passes here, so admission, the restore fence and the inverse of a
//! correction cannot be bypassed by a family of its own.
use super::{
    Error, MAX_CHILDREN, Properties, Result, Tx, Usage, params, props, string,
    table::{Column, Table, Type},
    text, usage,
};
use crate::Class;
use coordinode_core::graph::types::Value;
use omloom_contracts::ids::AssetRef;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a record costs the budget it is admitted to.
pub(in crate::disk) type Charge = (Class, u64);

/// Names the resource a record belongs to.
pub(in crate::disk) const ASSET_ID: Column = Column::new("asset_id", Type::Text).required();
/// Names the life of that resource the record was written for.
pub(in crate::disk) const INCARNATION: Column = Column::new("incarnation", Type::Text).required();

pub(in crate::disk) fn resource_props(target: AssetRef) -> Properties {
    props([
        ("asset_id", text(target.asset.to_string())),
        ("incarnation", text(target.incarnation.to_string())),
    ])
}

pub(in crate::disk) fn resource(row: &Properties) -> Result<AssetRef> {
    Ok(AssetRef {
        asset: string(row, "asset_id")?
            .parse()
            .map_err(|_| Error::Corrupt)?,
        incarnation: string(row, "incarnation")?
            .parse()
            .map_err(|_| Error::Corrupt)?,
    })
}

pub(in crate::disk) fn charged(table: &Table, row: &Properties) -> Result<Charge> {
    Ok(((table.class)(row)?, table.charge(row)?))
}

impl Tx<'_> {
    pub(in crate::disk) fn find(&self, table: &Table, key: &str) -> Result<Option<Properties>> {
        Ok(self
            .query(table.statements.find, params([("key", text(key))]))?
            .pop())
    }

    /// The stored ones of the records under these keys, by key.
    pub(in crate::disk) fn find_all(
        &self,
        table: &Table,
        keys: impl IntoIterator<Item = String>,
    ) -> Result<BTreeMap<String, Properties>> {
        let keys: BTreeSet<_> = keys.into_iter().collect();
        if keys.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.query(
            &format!(
                "UNWIND $keys AS key MATCH (n:{} {{{}:key}}) RETURN properties(n) AS p",
                table.label, table.key
            ),
            params([("keys", Value::Array(keys.into_iter().map(text).collect()))]),
        )?
        .into_iter()
        .map(|row| Ok((string(&row, table.key)?, row)))
        .collect()
    }

    /// Records naming one owner in an indexed property. More than one
    /// transaction may hold is refused instead of being cut short.
    pub(in crate::disk) fn find_by(
        &self,
        table: &Table,
        owner: &Column,
        value: impl Into<String>,
    ) -> Result<Vec<Properties>> {
        debug_assert!(
            owner.is_indexed() && table.columns().any(|column| column.name == owner.name),
            "{}.{} is read by owner without an index",
            table.label,
            owner.name
        );
        let rows = self.query(
            &format!(
                "MATCH (n:{} {{{}:$owner}}) RETURN properties(n) AS p LIMIT {}",
                table.label,
                owner.name,
                MAX_CHILDREN + 1
            ),
            params([("owner", text(value))]),
        )?;
        if rows.len() > MAX_CHILDREN {
            return Err(Error::Limit);
        }
        Ok(rows)
    }

    /// Every record of a family that is small by contract. More than `limit` is
    /// refused instead of being cut short.
    pub(in crate::disk) fn all(&self, table: &Table, limit: usize) -> Result<Vec<Properties>> {
        let rows = self.query(
            &format!(
                "MATCH (n:{}) RETURN properties(n) AS p LIMIT {}",
                table.label,
                limit + 1
            ),
            None,
        )?;
        if rows.len() > limit {
            return Err(Error::Limit);
        }
        Ok(rows)
    }

    /// Stores a record, replacing the one under the same key. `false` means the
    /// stored record already said the same and nothing was written.
    pub(in crate::disk) fn save(
        &mut self,
        table: &'static Table,
        key: &str,
        data: Properties,
    ) -> Result<bool> {
        let old = self.find(table, key)?;
        self.save_against(table, key, data, old.as_ref())
    }

    /// A preimage already read at this transaction's snapshot can be reused:
    /// the installation CAS guard protects it through the final commit.
    pub(in crate::disk) fn save_against(
        &mut self,
        table: &'static Table,
        key: &str,
        data: Properties,
        old: Option<&Properties>,
    ) -> Result<bool> {
        self.save_if_capacity(table, key, data, old)?
            .ok_or(Error::Limit)
    }

    /// Optional evidence can abstain on a logical quota refusal before staging a
    /// write: `None` is that refusal.
    pub(in crate::disk) fn save_if_capacity(
        &mut self,
        table: &'static Table,
        key: &str,
        mut data: Properties,
        old: Option<&Properties>,
    ) -> Result<Option<bool>> {
        self.require_unfenced()?;
        // A property without a value is absent: a caller that spells it as null
        // must still be recognised as saying the same thing.
        data.retain(|_, value| *value != Value::Null);
        data.insert(table.key.into(), text(key));
        if old == Some(&data) {
            return Ok(Some(false));
        }
        let new = charged(table, &data)?;
        let prior = old.map(|old| charged(table, old)).transpose()?;
        match self.account(prior, Some(new)) {
            Ok(()) => {}
            Err(Error::Limit) => return Ok(None),
            Err(error) => return Err(error),
        }
        if let Some(capture) = &mut self.inverse {
            capture.remember(table, key, old, prior.unwrap_or(new))?;
        }
        if old.is_some() {
            self.write(
                table.statements.replace,
                params([("key", text(key)), ("p", Value::Map(data))]),
            )?;
        } else {
            self.write(&table.creation(&data), Some(data.into_iter().collect()))?;
        }
        Ok(Some(true))
    }

    /// Changes some properties of a record already read in this transaction and
    /// leaves the rest unwritten. A change that moves the record to another
    /// budget goes through [`Tx::save`].
    pub(in crate::disk) fn amend(
        &mut self,
        table: &'static Table,
        key: &str,
        old: &Properties,
        changes: Properties,
    ) -> Result<()> {
        self.require_unfenced()?;
        let replaced: Properties = old
            .iter()
            .filter(|(name, _)| changes.contains_key(*name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        if replaced == changes {
            return Ok(());
        }
        let prior = charged(table, old)?;
        // Both partial charges include the same fixed part, so it cancels out.
        let bytes = (prior.1 - table.charge(&replaced)?)
            .checked_add(table.charge(&changes)?)
            .ok_or(Error::Limit)?;
        self.account(Some(prior), Some((prior.0, bytes)))?;
        if let Some(capture) = &mut self.inverse {
            capture.remember(table, key, Some(old), prior)?;
        }
        self.write(
            &format!(
                "MATCH (n:{} {{{}:$key}}) SET n += $changes",
                table.label, table.key
            ),
            params([("key", text(key)), ("changes", Value::Map(changes))]),
        )
    }

    pub(in crate::disk) fn remove(&mut self, table: &'static Table, key: &str) -> Result<()> {
        match self.find(table, key)? {
            Some(old) => self.remove_against(table, key, &old),
            None => self.require_unfenced(),
        }
    }

    /// Removes a record already read in this transaction.
    pub(in crate::disk) fn remove_against(
        &mut self,
        table: &'static Table,
        key: &str,
        old: &Properties,
    ) -> Result<()> {
        self.require_unfenced()?;
        let charge = charged(table, old)?;
        self.account(Some(charge), None)?;
        if let Some(capture) = &mut self.inverse {
            capture.remember(table, key, Some(old), charge)?;
        }
        self.write(table.statements.remove, params([("key", text(key))]))
    }

    /// A restored installation keeps every record as it was until its outcomes
    /// are reconciled.
    pub(in crate::disk) fn require_unfenced(&self) -> Result<()> {
        if self.root.get("restored") == Some(&Value::Bool(true)) {
            Err(Error::RecoveryRequired)
        } else {
            Ok(())
        }
    }

    /// Stages one statement as part of this change.
    pub(in crate::disk) fn write(
        &mut self,
        statement: &str,
        values: Option<HashMap<String, Value>>,
    ) -> Result<()> {
        self.store
            .db
            .execute_in_transaction(self.id.ok_or(Error::Corrupt)?, statement, values)?;
        self.changed = true;
        Ok(())
    }

    /// Moves the installation's counters from the charge of a record to the
    /// charge of its replacement. A refusal leaves them as they were.
    pub(in crate::disk) fn account(
        &mut self,
        old: Option<Charge>,
        new: Option<Charge>,
    ) -> Result<()> {
        let usage = self.usage_after(old, new)?;
        self.set_usage(usage)
    }

    /// Whether a new record of this charge fits beside everything stored.
    pub(in crate::disk) fn admits(&self, new: Charge) -> Result<bool> {
        match self
            .usage_after(None, Some(new))
            .and_then(|usage| self.validate_usage(&usage))
        {
            Ok(()) => Ok(true),
            Err(Error::Limit) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn usage_after(&self, old: Option<Charge>, new: Option<Charge>) -> Result<Usage> {
        let mut usage = usage(&self.root)?;
        if let Some((class, bytes)) = old {
            let class = class as usize;
            usage.rows[class] = usage.rows[class].checked_sub(1).ok_or(Error::Corrupt)?;
            usage.bytes[class] = usage.bytes[class]
                .checked_sub(bytes)
                .ok_or(Error::Corrupt)?;
        }
        if let Some((class, bytes)) = new {
            let class = class as usize;
            usage.rows[class] = usage.rows[class].checked_add(1).ok_or(Error::Limit)?;
            usage.bytes[class] = usage.bytes[class].checked_add(bytes).ok_or(Error::Limit)?;
        }
        Ok(usage)
    }
}
