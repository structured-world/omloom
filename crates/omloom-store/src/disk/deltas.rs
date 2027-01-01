//! Bounded inverse custody for an explicit inventory correction. Only changed
//! rows are captured, never a subtree, grants or external operation state.
use super::{stored::Charge, table::Table, *};
use serde::{Deserialize, Serialize};

pub(super) const ROWS: usize = 128;
pub(super) const BYTES: usize = 256 * 1024;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Capture {
    pub rows: BTreeMap<String, Option<Properties>>,
    /// Earlier records by their type and key; `None` did not exist before.
    pub records: BTreeMap<String, BTreeMap<String, Option<Properties>>>,
    #[serde(skip)]
    bytes: usize,
}
impl Capture {
    pub fn record(&mut self, key: &str, old: Option<&Properties>, class: Class) -> Result<()> {
        let class = old
            .map(|p| number(p, "class"))
            .transpose()?
            .unwrap_or(class as u64);
        if ![
            Class::Inventory as u64,
            Class::Evidence as u64,
            Class::Checkpoint as u64,
        ]
        .contains(&class)
            || self.rows.contains_key(key)
        {
            return Ok(());
        }
        // The indexed pair is derived from the relation endpoints on every write, including undo.
        let derived = old.and_then(|row| row.get("topology_pair"));
        let size = old.map(|p| number(p, "size")).transpose()?.unwrap_or(0);
        let size = match derived {
            Some(pair) => size
                .checked_sub(property_charge("topology_pair", pair, "relations"))
                .ok_or(Error::Corrupt)?,
            None => size,
        };
        let charge = usize::try_from(size)
            .map_err(|_| Error::Limit)?
            .checked_mul(6)
            .and_then(|v| v.checked_add(key.len() + 256))
            .ok_or(Error::Limit)?;
        let next = self.bytes.checked_add(charge).ok_or(Error::Limit)?;
        if self.len() == ROWS || next > BYTES {
            return Err(Error::Limit);
        }
        self.bytes = next;
        let before = old.map(|row| {
            row.iter()
                .filter(|(name, _)| name.as_str() != "topology_pair")
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        });
        self.rows.insert(key.into(), before);
        Ok(())
    }
    /// The resource as it was before, when the correction changed or removed it.
    pub fn resource(&self, asset: omloom_contracts::ids::AssetId) -> Option<&Properties> {
        let key = asset.to_string();
        resource::RESOURCES
            .iter()
            .find_map(|resource| self.records.get(resource.table.label)?.get(&key)?.as_ref())
    }
    fn len(&self) -> usize {
        self.rows.len() + self.records.values().map(BTreeMap::len).sum::<usize>()
    }
    /// Keeps what a record said before its first change here. Work, pending
    /// operations and retained detail are not taken back by an inverse.
    pub fn remember(
        &mut self,
        table: &Table,
        key: &str,
        old: Option<&Properties>,
        (class, bytes): Charge,
    ) -> Result<()> {
        if !matches!(
            class,
            Class::Inventory | Class::Evidence | Class::Checkpoint
        ) || self
            .records
            .get(table.label)
            .is_some_and(|records| records.contains_key(key))
        {
            return Ok(());
        }
        let bytes = if old.is_some() { bytes } else { 0 };
        let charge = usize::try_from(bytes)
            .map_err(|_| Error::Limit)?
            .checked_mul(6)
            .and_then(|v| v.checked_add(key.len() + 256))
            .ok_or(Error::Limit)?;
        let next = self.bytes.checked_add(charge).ok_or(Error::Limit)?;
        if self.len() == ROWS || next > BYTES {
            return Err(Error::Limit);
        }
        self.bytes = next;
        self.records
            .entry(table.label.into())
            .or_default()
            .insert(key.into(), old.cloned());
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        struct Output(Vec<u8>);
        impl std::io::Write for Output {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if bytes.len() > BYTES - self.0.len() {
                    return Err(std::io::ErrorKind::OutOfMemory.into());
                }
                self.0.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut output = Output(Vec::with_capacity(BYTES));
        serde_json::to_writer(&mut output, self).map_err(|_| Error::Limit)?;
        Ok(output.0)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > BYTES {
            return Err(Error::Corrupt);
        }
        let value: Self = serde_json::from_slice(bytes).map_err(|_| Error::Corrupt)?;
        if value.len() > ROWS || value.bytes > BYTES {
            return Err(Error::Corrupt);
        }
        Ok(value)
    }
}
