//! Who changed what: one entry per accepted revision of a subject, written in the
//! transaction of the change itself.
use super::{
    Properties, Result, Tx, bounded, int, props,
    table::{Column, Table, Type, table},
    text,
};
use crate::Class;
use coordinode_core::graph::types::Value;

/// What the entry is about: the identifier of a resource alone, or
/// `operation/<id>` and the like for anything else.
pub(super) const SUBJECT: Column = Column::new("subject", Type::Text).required().indexed();

pub(super) static AUDIT: Table = table!(
    "OmAuditEntry",
    "entry",
    |_| Ok(Class::Detail),
    &[
        SUBJECT,
        Column::new("revision", Type::Int).required(),
        Column::new("actor", Type::Text).required(),
        Column::new("action", Type::Text).required(),
        Column::new("at", Type::Int).required(),
        Column::new("pinned", Type::Flag).required(),
    ],
);

/// The complete record, its key included: an operation reserves room for the
/// entries that will settle it.
pub(super) fn entry(
    subject: &str,
    actor: &str,
    action: &str,
    revision: u64,
    now: u64,
) -> Result<Properties> {
    Ok(props([
        ("entry", text(format!("{subject}/{revision}"))),
        ("subject", text(subject)),
        ("revision", int(revision)?),
        ("actor", text(actor)),
        ("action", text(action)),
        ("at", int(now)?),
        ("pinned", Value::Bool(false)),
    ]))
}

impl Tx<'_> {
    pub(super) fn audit(
        &mut self,
        subject: &str,
        actor: &str,
        action: &str,
        revision: u64,
        now: u64,
    ) -> Result<()> {
        bounded(actor)?;
        self.save(
            &AUDIT,
            &format!("{subject}/{revision}"),
            entry(subject, actor, action, revision, now)?,
        )?;
        Ok(())
    }
}
