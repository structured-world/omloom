//! What an operator was shown and may still accept. An actor has one preview at
//! a time, whichever command prepared it, and the next one replaces it.
use super::*;
use crate::disk::table::{Column, Table, Type, table};

/// Drafts one actor can have left from before a replacement.
const MAX_PENDING: usize = 4;

const OWNER: Column = Column::new("owner", Type::Text).required().indexed();

pub(in crate::disk) static PREVIEW: Table = table!(
    "OmReviewPreview",
    "preview_id",
    |_| Ok(Class::Review),
    &[
        OWNER,
        Column::new("purpose", Type::Text).required(),
        // The inventory revision the preview is valid for.
        Column::new("revision", Type::Int).required(),
        Column::new("expires", Type::Int).required(),
        Column::new("working", Type::Bytes).required(),
        Column::new("proposal", Type::Bytes).required(),
        // Names the register and, line by line, the objects a CSV import maps.
        Column::new("source", Type::Text),
        Column::new("external_ids", Type::Texts),
        // The access snapshot an identity correction was reviewed under.
        Column::new("authority_revision", Type::Int),
    ],
);

/// The command that prepared a preview and alone may accept it.
#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Csv,
    Host,
    Correction,
}

impl Purpose {
    fn name(self) -> &'static str {
        match self {
            Self::Csv => "csv-import",
            Self::Host => "host-import",
            Self::Correction => "identity-correction",
        }
    }
}

/// The selection a preview belongs to, without the revision it was sent with.
fn selector(working: &api::WorkingContext) -> Vec<u8> {
    let mut selector = working.clone();
    selector.expected = None;
    selector.encode_to_vec()
}

/// A proposal ready for custody, with what its purpose needs besides.
pub(super) struct Draft {
    pub(super) purpose: Purpose,
    pub(super) proposal: Vec<u8>,
    pub(super) extra: Properties,
}

pub(super) struct Kept {
    pub(super) id: String,
    pub(super) revision: u64,
    pub(super) expires: u64,
}

impl Tx<'_> {
    /// The preview this actor may accept now, exactly as it was reviewed.
    pub(super) fn reviewed(
        &self,
        context: &Context,
        id: &str,
        purpose: Purpose,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<Properties> {
        let row = self.find(&PREVIEW, id)?.ok_or(Error::Expired)?;
        if string(&row, "owner")? != context.actor
            || (row.contains_key("authority_revision")
                && number(&row, "authority_revision")? != context.authority_revision)
        {
            return Err(Error::Denied);
        }
        if number(&row, "expires")? <= now {
            return Err(Error::Expired);
        }
        if number(&row, "revision")? != number(&self.root, "revision")?
            || string(&row, "purpose")? != purpose.name()
            || binary(&row, "working")? != selector(working)
        {
            return Err(Error::Conflict);
        }
        Ok(row)
    }

    /// Takes `draft` into custody in place of the actor's earlier previews and
    /// names the revision the commit will reach. A draft that repeats the
    /// current preview keeps that one and writes nothing.
    pub(super) fn keep_preview(
        &mut self,
        context: &Context,
        draft: Draft,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<Kept> {
        let base = number(&self.root, "revision")?;
        let working = selector(working);
        let pending = self.find_by(&PREVIEW, &OWNER, &context.actor)?;
        if pending.len() > MAX_PENDING {
            return Err(Error::Limit);
        }
        for row in &pending {
            let expires = number(row, "expires")?;
            if number(row, "revision")? == base
                && expires > now
                && string(row, "purpose")? == draft.purpose.name()
                && binary(row, "proposal")? == draft.proposal
                && binary(row, "working")? == working
                && draft
                    .extra
                    .iter()
                    .all(|(name, value)| row.get(name) == Some(value))
            {
                return Ok(Kept {
                    id: string(row, "preview_id")?,
                    revision: base,
                    expires,
                });
            }
        }
        for row in &pending {
            self.remove_against(&PREVIEW, &string(row, "preview_id")?, row)?;
        }
        let id = AuthorityId::generate().to_string();
        let revision = base.checked_add(1).ok_or(Error::Limit)?;
        let expires = now
            .checked_add(self.store.policy.review_age_ms)
            .ok_or(Error::Limit)?;
        let mut data = draft.extra;
        data.extend(props([
            ("preview_id", text(&id)),
            ("owner", text(&context.actor)),
            ("purpose", text(draft.purpose.name())),
            ("revision", int(revision)?),
            ("expires", int(expires)?),
            ("working", Value::Binary(working)),
            ("proposal", Value::Binary(draft.proposal)),
        ]));
        // An explicit review has priority over disposable discovery. Scan
        // ingestion, bounded by its own source, follows ordinary admission.
        self.reclaim_recreations(stored::charged(&PREVIEW, &data)?)?;
        self.save_against(&PREVIEW, &id, data, None)?;
        Ok(Kept {
            id,
            revision,
            expires,
        })
    }
}
