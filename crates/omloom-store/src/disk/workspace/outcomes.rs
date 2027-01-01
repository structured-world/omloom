//! What an accepted creation answered, kept so that a repeated request after a
//! lost reply gets the same resources instead of creating them again.
use super::*;
use crate::disk::table::{Column, Table, Type, table};

/// Created resources of one series, newest first, offered when it is repeated.
const SERIES: Column = Column::new("series", Type::Text).indexed();

/// The answer to one accepted request. Once it expires, the installation revision
/// or preview the request was prepared on is no longer admissible.
pub(in crate::disk) static OUTCOME: Table = table!(
    "OmMutationOutcome",
    "admission",
    |_| Ok(Class::Detail),
    &[
        Column::new("actor", Type::Text).required(),
        Column::new("digest", Type::Bytes).required(),
        // Exact references of what was created, the requested resource first.
        Column::new("targets", Type::Texts).required(),
        // The installation revision the creation produced.
        Column::new("revision", Type::Int).required(),
        Column::new("at", Type::Int).required(),
        Column::new("pinned", Type::Flag).required(),
        SERIES,
        // Present for a received device: the unit of the plan it fulfilled.
        Column::new("plan_id", Type::Text),
        Column::new("material", Type::Int),
        Column::new("unit", Type::Int),
    ],
);

pub(in crate::disk::workspace) enum Outcome<'a> {
    Revision(&'a str),
    Contextual {
        domain: &'a str,
        source: AssetRef,
        include_descendants: bool,
    },
    /// Confirms a saved preview, by its id.
    Preview(&'a str),
    Receipt {
        plan: &'a str,
        material: u32,
        unit: u32,
    },
}

impl Outcome<'_> {
    /// What the request consumed by being accepted: nothing else can be accepted
    /// on the same installation revision, or from the same preview.
    fn admission(&self, working: &api::WorkingContext) -> Option<String> {
        match self {
            Self::Revision(_) | Self::Contextual { .. } | Self::Receipt { .. } => {
                working.expected.map(|base| base.to_string())
            }
            Self::Preview(id) => Some(format!("preview/{id}")),
        }
    }

    fn domain(&self) -> &str {
        match self {
            Self::Revision(domain) | Self::Contextual { domain, .. } => domain,
            Self::Preview(_) => "preview",
            Self::Receipt { .. } => "physical-receipt",
        }
    }
}

fn series(actor: &str, domain: &str, source: AssetRef) -> String {
    let mut digest = Sha256::new();
    digest.update(domain.as_bytes());
    digest.update(network::identity(source).as_bytes());
    digest.update(actor.as_bytes());
    base16ct::lower::encode_string(&digest.finalize())
}

fn fingerprint(working: &api::WorkingContext, input: &[u8], domain: &str) -> Vec<u8> {
    let mut digest = Sha256::new();
    digest.update(domain.as_bytes());
    digest.update(working.encode_to_vec());
    digest.update(input);
    digest.finalize().to_vec()
}

fn targets(row: &Properties) -> Result<Vec<AssetRef>> {
    let Some(Value::Array(values)) = row.get("targets") else {
        return Err(Error::Corrupt);
    };
    values
        .iter()
        .map(|value| network::groups::reference(value.as_str().ok_or(Error::Corrupt)?))
        .collect()
}

impl Tx<'_> {
    pub(in crate::disk::workspace) fn creation_outcome(
        &self,
        context: &Context,
        working: &api::WorkingContext,
        input: &[u8],
        outcome: Outcome<'_>,
    ) -> Result<Option<api::Mutation>> {
        let Some(admission) = outcome.admission(working) else {
            return Ok(None);
        };
        let Some(row) = self.find(&OUTCOME, &admission)? else {
            return Ok(None);
        };
        if string(&row, "actor")? != context.actor
            || binary(&row, "digest")? != fingerprint(working, input, outcome.domain())
        {
            return Err(Error::Conflict);
        }
        let created = targets(&row)?;
        if created.len() > MAX_IMPORT {
            return Err(Error::Corrupt);
        }
        let mut selector = if matches!(outcome, Outcome::Receipt { .. }) {
            api::WorkingContext::default()
        } else {
            working.clone()
        };
        selector.expected = None;
        if matches!(
            outcome,
            Outcome::Contextual {
                include_descendants: true,
                ..
            }
        ) && let Some(focus) = selector.focus.clone()
        {
            // Discovery is admitted within the focused branch, including descendants.
            self.selection(context, &selector, false)?;
            selector.focus = None;
            selector.roots = vec![focus];
        }
        let selection = self.selection(context, &selector, false)?;
        for (index, target) in created.iter().enumerate() {
            self.visible_asset(context, *target)?;
            if index == 0 {
                selection.contains(*target, self)?;
            }
        }
        Ok(Some(api::Mutation {
            revision: number(&row, "revision")?,
            targets: created.into_iter().map(target_wire).collect(),
            affected: 0,
        }))
    }

    pub(in crate::disk::workspace) fn save_creation_outcome(
        &mut self,
        context: &Context,
        working: &api::WorkingContext,
        input: &[u8],
        targets: &[wire::AssetRef],
        now: u64,
        outcome: Outcome<'_>,
    ) -> Result<()> {
        let Some(admission) = outcome.admission(working) else {
            return Ok(());
        };
        let base = number(&self.root, "revision")?;
        if working.expected.is_some_and(|expected| expected != base) {
            return Err(Error::Conflict);
        }
        let mut row = props([
            ("actor", text(&context.actor)),
            (
                "digest",
                Value::Binary(fingerprint(working, input, outcome.domain())),
            ),
            (
                "targets",
                Value::Array(
                    targets
                        .iter()
                        .map(|t| parse_target(Some(t)).map(|t| text(network::identity(t))))
                        .collect::<Result<_>>()?,
                ),
            ),
            ("revision", int(base.checked_add(1).ok_or(Error::Limit)?)?),
            ("at", int(now)?),
            ("pinned", Value::Bool(false)),
        ]);
        match outcome {
            Outcome::Contextual { domain, source, .. } => {
                row.insert(
                    SERIES.name.into(),
                    text(series(&context.actor, domain, source)),
                );
            }
            Outcome::Receipt {
                plan,
                material,
                unit,
            } => {
                row.insert("plan_id".into(), text(plan));
                row.insert("material".into(), int(u64::from(material))?);
                row.insert("unit".into(), int(u64::from(unit))?);
            }
            Outcome::Revision(_) | Outcome::Preview(_) => {}
        }
        self.save(&OUTCOME, &admission, row)?;
        Ok(())
    }

    /// The device received on this installation revision, whoever asks: the caller
    /// checks the actor and the current rights to it.
    pub(in crate::disk::workspace) fn outcome_at(&self, base: u64) -> Result<Option<Properties>> {
        self.find(&OUTCOME, &base.to_string())
    }

    pub(in crate::disk::workspace) fn recent_creation_targets(
        &self,
        context: &Context,
        domain: &str,
        source: AssetRef,
    ) -> Result<Vec<AssetRef>> {
        let rows = self.query(
            "MATCH (n:OmMutationOutcome {series:$series}) RETURN properties(n) AS p ORDER BY n.revision DESC LIMIT 25",
            params([("series", text(series(&context.actor, domain, source)))]),
        )?;
        let mut recent = Vec::new();
        for row in &rows {
            let target = *targets(row)?.first().ok_or(Error::Corrupt)?;
            if !recent.contains(&target) {
                recent.push(target);
            }
        }
        Ok(recent)
    }
}

/// The one device a receipt created.
pub(in crate::disk::workspace) fn received(row: &Properties) -> Result<AssetRef> {
    match targets(row)?[..] {
        [target] => Ok(target),
        _ => Err(Error::Corrupt),
    }
}
