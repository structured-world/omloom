use super::super::{
    host_identity::IDENTITY_CLAIM,
    mappings::HOST_MAPPING,
    source_layout::{Family, Relocation},
};
use super::*;

#[cfg(test)]
mod tests;

fn renamed(mapping: &api::IdentityMapping, name: &str) -> String {
    if let Some(choice) = mapping.sources.iter().find(|choice| name == choice.before) {
        return choice.after.clone();
    }
    let mut longest: Option<(&api::IdentitySourceChoice, &str)> = None;
    for choice in &mapping.sources {
        if let Some((previous, _)) = longest
            && previous.before.len() >= choice.before.len()
        {
            continue;
        }
        if let Some(part) = name
            .strip_prefix(choice.before.as_str())
            .and_then(|rest| rest.strip_prefix(" / "))
        {
            longest = Some((choice, part));
        }
    }
    match longest {
        Some((choice, part)) => format!("{} / {part}", choice.after),
        None => name.into(),
    }
}
fn require(context: &Context, from: AssetRef, to: AssetRef, kind: i32, field: &str) -> Result<()> {
    for target in [from, to] {
        if !context.field(target, kind, field, false) || !context.field(target, kind, field, true) {
            return Err(Error::Denied);
        }
    }
    Ok(())
}
impl Tx<'_> {
    pub(super) fn move_correction_observations(
        &mut self,
        context: &Context,
        from: AssetRef,
        to: AssetRef,
        kind: i32,
    ) -> Result<()> {
        let moved = self.evidence(from.asset)?;
        let mut claims = moved.iter().peekable();
        if claims.peek().is_none() {
            return Ok(());
        }
        let existing = self.evidence(to.asset)?;
        for (id, claim) in claims {
            require(context, from, to, kind, &claim.field)?;
            let next = evidence::claim_id(to.asset, claim.layer, &claim.source, &claim.field);
            if existing.get(&next).is_some() {
                return Err(Error::Conflict);
            }
            self.move_claim(id, claim, to.asset)?;
        }
        self.evidence(to.asset)?.admit(&wire::Asset::default())
    }

    pub(super) fn move_correction_sources(
        &mut self,
        context: &Context,
        mapping: &api::IdentityMapping,
        from: AssetRef,
        to: AssetRef,
        kind: i32,
    ) -> Result<()> {
        if mapping.sources.len() > 8 {
            return Err(Error::Limit);
        }
        let mut choices = BTreeSet::new();
        for choice in &mapping.sources {
            if choice.before.is_empty()
                || choice.after.is_empty()
                || choice.before.len() > 100
                || choice.after.len() > 80
                || choice
                    .before
                    .chars()
                    .chain(choice.after.chars())
                    .any(char::is_control)
                || !choices.insert(choice.before.as_str())
            {
                return Err(Error::Invalid);
            }
        }
        let identities = self.identity_claims(from)?;
        if identities.len() + self.identity_claims(to)?.len() > host_identity::MAX_EVIDENCE {
            return Err(Error::Limit);
        }
        for old in identities {
            require(context, from, to, kind, host_identity::FIELD)?;
            let mut row = old.clone();
            row.extend(stored::resource_props(to));
            row.insert(
                "source".into(),
                text(renamed(mapping, &string(&old, "source")?)),
            );
            self.save_against(
                &IDENTITY_CLAIM,
                &string(&old, IDENTITY_CLAIM.key)?,
                row,
                Some(&old),
            )?;
        }
        let mapped = self.host_mappings(from, MAX_CHILDREN)?;
        if mapped.len() + self.host_mappings(to, MAX_CHILDREN)?.len() > MAX_CHILDREN {
            return Err(Error::Limit);
        }
        for old in mapped {
            require(context, from, to, kind, host_identity::FIELD)?;
            let mut row = old.clone();
            row.extend(stored::resource_props(to));
            mappings::set_label(&mut row, &renamed(mapping, mappings::label(&old)?))?;
            self.save_against(
                &HOST_MAPPING,
                &string(&old, HOST_MAPPING.key)?,
                row,
                Some(&old),
            )?;
        }
        let csv = self.csv_mappings(from)?;
        if csv.len() > 128 {
            return Err(Error::Limit);
        }
        for old in csv {
            let mut row = old.clone();
            row.insert("retired".into(), Value::Bool(true));
            self.save_against(
                &exchange::CSV_MAPPING,
                &string(&old, "mapping_id")?,
                row,
                Some(&old),
            )?;
        }
        for family in [Family::Addresses, Family::Network] {
            let old_sources = self.current_sources(family, from)?;
            if old_sources.len() + self.current_sources(family, to)?.len()
                > current_facts::MAX_SOURCES
            {
                return Err(Error::Limit);
            }
            for source in old_sources {
                require(context, from, to, kind, family.field())?;
                let old = string(&source, "source_id")?;
                let name = renamed(mapping, &string(&source, "source")?);
                let binding = source.get("binding").and_then(Value::as_str);
                let new = family.key(to, &name, binding);
                self.relocate_source(
                    Some(context),
                    Relocation {
                        from,
                        to,
                        old: &old,
                        new: &new,
                        name: &name,
                        binding,
                        family,
                    },
                )?;
            }
            let summaries = self.current_sources(family, to)?;
            let count = summaries.iter().try_fold(0u64, |sum, row| {
                sum.checked_add(number(row, "fact_count")?)
                    .ok_or(Error::Limit)
            })?;
            if count > family.limit() as u64 {
                return Err(Error::Limit);
            }
            if family == Family::Network {
                let bytes = summaries.iter().try_fold(0u64, |sum, row| {
                    sum.checked_add(number(row, "fact_bytes")?)
                        .ok_or(Error::Limit)
                })?;
                if bytes > current_facts::MAX_BYTES as u64 {
                    return Err(Error::Limit);
                }
            }
        }
        Ok(())
    }
}
