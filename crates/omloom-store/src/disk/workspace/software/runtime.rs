//! The runtime that issued a container's identity. Object ids mean something only
//! within one runtime, so a container keeps the runtime it was first placed on even
//! while it is not connected to any.
use super::*;
use crate::disk::table::{Column, Table, Type, table};

const RUNTIME_ID: Column = Column::new("runtime_id", Type::Text).required();
const RUNTIME_INCARNATION: Column = Column::new("runtime_incarnation", Type::Text).required();
/// Recognises one instance of that runtime. Recorded once the container's fields
/// name it completely, and then no other container can claim it.
const INSTANCE: Column = Column::new("instance", Type::Text).indexed();

pub(in crate::disk) static CONTAINER_RUNTIME: Table = table!(
    "OmContainerRuntime",
    "asset_id",
    |_| Ok(Class::Inventory),
    &[
        stored::INCARNATION,
        RUNTIME_ID,
        RUNTIME_INCARNATION,
        INSTANCE
    ],
);

fn instance(runtime: AssetRef, id: &str, lifetime: &str) -> String {
    let mut digest = Sha256::new();
    let asset = runtime.asset.to_string();
    let incarnation = runtime.incarnation.to_string();
    for part in [asset.as_str(), incarnation.as_str(), id, lifetime] {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part);
    }
    base16ct::lower::encode_string(&digest.finalize())
}

fn runtime_of(row: &Properties) -> Result<AssetRef> {
    Ok(AssetRef {
        asset: string(row, RUNTIME_ID.name)?
            .parse()
            .map_err(|_| Error::Corrupt)?,
        incarnation: string(row, RUNTIME_INCARNATION.name)?
            .parse()
            .map_err(|_| Error::Corrupt)?,
    })
}

impl Tx<'_> {
    /// Records the runtime of a container and, once known, which of its instances the
    /// container is. Neither changes afterwards: disconnecting the container or
    /// restarting the runtime cannot relabel it. Removing the container releases both.
    pub(in crate::disk) fn bind_container_runtime(
        &mut self,
        container: AssetRef,
        runtime: Option<AssetRef>,
    ) -> Result<()> {
        let key = asset_key(container);
        let old = self.find(&CONTAINER_RUNTIME, &key)?;
        let recorded = old.as_ref().map(runtime_of).transpose()?;
        let runtime = match (runtime, recorded) {
            (Some(runtime), Some(recorded)) if runtime != recorded => return Err(Error::Conflict),
            (Some(runtime), _) | (None, Some(runtime)) => runtime,
            (None, None) => return Ok(()),
        };
        let mut row = stored::resource_props(container);
        row.extend(props([
            (RUNTIME_ID.name, text(runtime.asset.to_string())),
            (
                RUNTIME_INCARNATION.name,
                text(runtime.incarnation.to_string()),
            ),
        ]));
        let stored = self.asset(container)?;
        let [id, lifetime] =
            CONTAINER_IDENTITY.map(|name| stored.get(name).and_then(Value::as_str));
        let claimed = old.as_ref().and_then(|row| row.get(INSTANCE.name));
        if let (Some(id), Some(lifetime)) = (id, lifetime) {
            let instance = instance(runtime, id, lifetime);
            match claimed {
                Some(claimed) if claimed.as_str() != Some(&instance) => {
                    return Err(Error::Conflict);
                }
                Some(_) => {}
                None if self.container_of(&instance)?.is_some() => return Err(Error::Conflict),
                None => {}
            }
            row.insert(INSTANCE.name.into(), text(instance));
        } else if let Some(claimed) = claimed {
            row.insert(INSTANCE.name.into(), claimed.clone());
        }
        self.save_against(&CONTAINER_RUNTIME, &key, row, old.as_ref())?;
        Ok(())
    }

    /// The container that claimed an instance. The installation admits one change at
    /// a time, so a claim checked in a transaction still holds when it commits.
    fn container_of(&self, instance: &str) -> Result<Option<AssetRef>> {
        let claims = self.find_by(&CONTAINER_RUNTIME, &INSTANCE, instance)?;
        match &claims[..] {
            [] => Ok(None),
            [claim] => stored::resource(claim).map(Some),
            _ => Err(Error::Corrupt),
        }
    }

    pub(in crate::disk::workspace) fn recorded_runtime_instance(
        &self,
        runtime: AssetRef,
        fields: &[wire::Field],
    ) -> Result<Option<AssetRef>> {
        let value = |name| match field_value(fields, name) {
            Some(field::Value::Text(value)) => Some(value.as_str()),
            _ => None,
        };
        let (Some(id), Some(lifetime)) =
            (value(CONTAINER_IDENTITY[0]), value(CONTAINER_IDENTITY[1]))
        else {
            return Ok(None);
        };
        self.container_of(&instance(runtime, id, lifetime))
    }
}
