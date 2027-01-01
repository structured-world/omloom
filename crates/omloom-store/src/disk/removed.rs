//! What is left of a resource that is gone. Its identity is never given out again,
//! and one removed as a duplicate still leads to the resource that stayed.
use super::{
    Error, Properties, Result, Tx, stored,
    stored::INCARNATION,
    string,
    table::{Column, Table, Type, table},
    text,
};
use crate::Class;
use omloom_contracts::ids::{AssetId, AssetRef};

#[cfg(test)]
mod tests;

pub(in crate::disk) static REMOVED: Table = table!(
    "OmRemovedAsset",
    "asset_id",
    |_| Ok(Class::Checkpoint),
    &[
        INCARNATION,
        // The resource that stayed when this one was recognised as its duplicate.
        Column::new("retained_id", Type::Text),
        Column::new("retained_incarnation", Type::Text),
    ]
);

pub(in crate::disk) struct Removed {
    pub(in crate::disk) target: AssetRef,
    pub(in crate::disk) retained: Option<AssetRef>,
}

impl Removed {
    fn read(row: &Properties) -> Result<Self> {
        let retained = if row.contains_key("retained_id") {
            Some(AssetRef {
                asset: string(row, "retained_id")?
                    .parse()
                    .map_err(|_| Error::Corrupt)?,
                incarnation: string(row, "retained_incarnation")?
                    .parse()
                    .map_err(|_| Error::Corrupt)?,
            })
        } else {
            None
        };
        Ok(Self {
            target: stored::resource(row)?,
            retained,
        })
    }
}

impl Tx<'_> {
    pub(in crate::disk) fn removed(&self, asset: AssetId) -> Result<Option<Removed>> {
        self.find(&REMOVED, &asset.to_string())?
            .as_ref()
            .map(Removed::read)
            .transpose()
    }

    /// An identity that was removed once names nothing else.
    pub(in crate::disk) fn require_not_removed(&self, asset: AssetId) -> Result<()> {
        match self.find(&REMOVED, &asset.to_string())? {
            Some(_) => Err(Error::Conflict),
            None => Ok(()),
        }
    }

    pub(in crate::disk) fn mark_removed(
        &mut self,
        target: AssetRef,
        retained: Option<AssetRef>,
    ) -> Result<()> {
        let mut row = stored::resource_props(target);
        if let Some(retained) = retained {
            row.insert("retained_id".into(), text(retained.asset.to_string()));
            row.insert(
                "retained_incarnation".into(),
                text(retained.incarnation.to_string()),
            );
        }
        self.save(&REMOVED, &target.asset.to_string(), row)?;
        Ok(())
    }
}
