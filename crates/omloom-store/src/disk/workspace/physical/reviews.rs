//! Current judgments live with their owning plan step. Fixed-window counters
//! contain no resource identities and expire through ordinary detail cleanup.
use super::*;
use crate::disk::table::{Column, Table, Type, table};

/// How often one judgment was made by readers of the same scope in one window. It
/// counts answers and names no resource.
pub(super) static QUALITY: Table = table!(
    "OmReplacementQuality",
    "bucket",
    |_| Ok(Class::Detail),
    &[
        Column::new("scope", Type::Text).required().indexed(),
        Column::new("expires", Type::Int).required(),
        Column::new("rule", Type::Int).required(),
        Column::new("component_kind", Type::Int).required(),
        Column::new("strength", Type::Int).required(),
        Column::new("decision", Type::Int).required(),
        Column::new("reason", Type::Int).required(),
        Column::new("occurrences", Type::Int).required(),
    ],
    records::SETTLED,
);

pub(super) fn check_saved_feedback(
    plan: &api::PhysicalPlan,
    existing: Option<&api::PhysicalPlan>,
) -> Result<()> {
    for step in &plan.steps {
        if let Some(api::physical_step::Action::Replacement(replacement)) = &step.action {
            let prior = existing
                .and_then(|p| {
                    replacement_steps(p).find(|r| {
                        r.position == replacement.position
                            && r.previous == replacement.previous
                            && r.replacement == replacement.replacement
                            && r.source_position == replacement.source_position
                            && r.previous_binding == replacement.previous_binding
                            && r.previous_revision == replacement.previous_revision
                    })
                })
                .and_then(|r| r.feedback.as_ref());
            if replacement.feedback.as_ref() != prior {
                return Err(Error::Invalid);
            }
        }
    }
    Ok(())
}

fn scope(context: &Context, working: &api::WorkingContext) -> Result<String> {
    // Read scope, not authorship or write privileges, determines disclosure.
    // The host supplies grants and their revision; callers select only roots.
    // Drawer focus is navigation, not a new persisted quality population.
    if working.roots.len() > MAX_BULK {
        return Err(Error::Limit);
    }
    for root in &working.roots {
        parse_target(Some(root))?;
    }
    // Validated canonical UUID text has the same pair ordering as the nominal identities.
    let mut roots: Vec<_> = working.roots.iter().collect();
    roots
        .sort_unstable_by(|a, b| (&a.asset_id, &a.incarnation).cmp(&(&b.asset_id, &b.incarnation)));
    roots.dedup();
    let mut hash = Sha256::new();
    hash.update(context.authority_revision.to_le_bytes());
    let mut grants: Vec<_> = context
        .grants
        .iter()
        .map(|grant| Sha256::digest(format!("{:?}/{:?}", grant.scope, grant.read).as_bytes()))
        .collect();
    grants.sort_unstable();
    grants.dedup();
    for grant in grants {
        hash.update(grant);
    }
    // Two validated UUID strings, each with its one-byte protobuf tag and length.
    let mut encoded = [0_u8; 2 * (2 + 36)];
    for root in roots {
        root.encode(&mut encoded.as_mut_slice())
            .map_err(|_| Error::Corrupt)?;
        hash.update(encoded.as_slice());
    }
    Ok(base16ct::lower::encode_string(&hash.finalize()))
}
fn bucket(value: &api::PhysicalReplacementFeedback) -> String {
    format!(
        "{}/{}/{}/{}/{}/{}/{}",
        value.scope,
        value.until_ms,
        value.rule,
        value.component_kind,
        value.strength,
        value.decision,
        value.reason
    )
}
fn valid_decision(decision: i32, reason: i32) -> Result<()> {
    use api::{PhysicalReplacementDecision as D, PhysicalReplacementReason as R};
    match (D::try_from(decision), R::try_from(reason)) {
        (Ok(D::Confirmed | D::Rejected | D::Deferred), Ok(_)) => Ok(()),
        _ => Err(Error::Invalid),
    }
}
impl Tx<'_> {
    pub(super) fn reconcile_saved_feedback(
        &mut self,
        previous: &api::PhysicalPlan,
        current: &api::PhysicalPlan,
        now: u64,
    ) -> Result<()> {
        for replacement in replacement_steps(previous) {
            if let Some(feedback) = replacement.feedback.as_deref()
                && !replacement_steps(current)
                    .any(|value| value.feedback.as_deref() == Some(feedback))
            {
                self.quality_delta(feedback, false, now)?;
            }
        }
        Ok(())
    }
    fn replacement_hypothesis(
        &self,
        value: &api::PhysicalReplacement,
    ) -> Result<(api::PhysicalReplacementHypothesis, i32)> {
        let mut hash = Sha256::new();
        hash.update(b"replacement-rules-1");
        let mut component_kind = api::PhysicalComponentKind::Unspecified as i32;
        for reference in [
            value.position.as_ref(),
            value.previous.as_ref(),
            value.replacement.as_ref(),
            value.source_position.as_ref(),
        ] {
            if let Some(reference) = reference {
                hash.update(reference.encode_to_vec());
                let item = parse_target(Some(reference))?;
                hash.update(number(&self.asset(item)?, "revision")?.to_le_bytes());
                if let Some(definition) = self.physical_definition(item)? {
                    hash.update(definition.encode_to_vec());
                    if value.previous.as_ref() == Some(reference) {
                        component_kind = definition.component_kind;
                    }
                }
            } else {
                hash.update([0]);
            }
        }
        let same = value.previous.is_some() && value.previous == value.replacement;
        let binding_current = match self.replacement_basis(value) {
            Ok(Some(binding)) => {
                hash.update(binding.encode_to_vec());
                true
            }
            Ok(None) | Err(Error::Conflict | Error::Incomplete) => false,
            Err(error) => return Err(error),
        };
        let (strength, explanation) = if same {
            (
                api::PhysicalReplacementStrength::EstablishedIdentity as i32,
                "The selected asset identity is unchanged. Reseat or move is plausible; this does not prove attachment or service continuity.",
            )
        } else if binding_current && value.replacement.is_some() {
            (
                api::PhysicalReplacementStrength::Contextual as i32,
                "Distinct adopted assets and a current predecessor binding support a possible replacement. An addition, moved part or wrong predecessor remain alternatives. Model, name and IP are not identity proof.",
            )
        } else {
            (
                api::PhysicalReplacementStrength::Limited as i32,
                "Predecessor or current occupancy evidence is incomplete. Removal, source error, addition and replacement remain unresolved alternatives.",
            )
        };
        Ok((
            api::PhysicalReplacementHypothesis {
                basis: base16ct::lower::encode_string(&hash.finalize()),
                rule: 1,
                strength,
                explanation: explanation.into(),
            },
            component_kind,
        ))
    }
    fn quality_delta(
        &mut self,
        value: &api::PhysicalReplacementFeedback,
        add: bool,
        now: u64,
    ) -> Result<()> {
        if value.until_ms <= now {
            return Ok(());
        }
        let key = bucket(value);
        let old = self.find(&QUALITY, &key)?;
        let count = old
            .as_ref()
            .map(|p| number(p, "occurrences"))
            .transpose()?
            .unwrap_or(0);
        let count = if add {
            count.checked_add(1)
        } else {
            count.checked_sub(1)
        }
        .ok_or(Error::Corrupt)?;
        if count == 0 {
            if let Some(old) = &old {
                self.remove_against(&QUALITY, &key, old)?;
            }
            return Ok(());
        }
        let at = value
            .until_ms
            .checked_sub(self.store.policy.detail_age_ms)
            .ok_or(Error::Corrupt)?;
        self.save_against(
            &QUALITY,
            &key,
            props([
                ("scope", text(&value.scope)),
                ("at", int(at)?),
                ("expires", int(value.until_ms)?),
                ("occurrences", int(count)?),
                ("rule", int(u64::from(value.rule))?),
                ("component_kind", int(value.component_kind as u64)?),
                (
                    "strength",
                    int(u64::try_from(value.strength).map_err(|_| Error::Corrupt)?)?,
                ),
                ("decision", int(value.decision as u64)?),
                ("reason", int(value.reason as u64)?),
            ]),
            old.as_ref(),
        )?;
        Ok(())
    }
    pub(super) fn review_replacement(
        &mut self,
        context: &Context,
        request: api::PhysicalReplacementReview,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<(api::PhysicalPlan, api::PhysicalReplacementHypothesis)> {
        let key = request.plan.as_ref().ok_or(Error::Invalid)?;
        let mut plan =
            self.load_physical_plan(context, key, working, request.decision.is_some())?;
        let step = plan
            .steps
            .get(request.step as usize)
            .ok_or(Error::Invalid)?;
        let Some(api::physical_step::Action::Replacement(replacement)) = &step.action else {
            return Err(Error::Invalid);
        };
        let (hypothesis, kind) = self.replacement_hypothesis(replacement)?;
        let Some(decision) = request.decision else {
            if request.basis.is_some() || request.reason != 0 {
                return Err(Error::Invalid);
            }
            return Ok((plan, hypothesis));
        };
        valid_decision(decision, request.reason)?;
        if key.revision == 0 || request.basis.as_ref() != Some(&hypothesis.basis) {
            return Err(Error::Conflict);
        }
        let scope = scope(context, working)?;
        let old = replacement.feedback.as_ref();
        if let Some(old) = old {
            if old.scope != scope {
                return Err(Error::Denied);
            }
            if old.until_ms <= now {
                return Err(Error::Expired);
            }
            if old.basis == hypothesis.basis
                && old.decision == decision
                && old.reason == request.reason
            {
                return Ok((plan, hypothesis));
            }
        }
        let duration = self.store.policy.detail_age_ms;
        let until = (now / duration)
            .checked_add(1)
            .and_then(|n| n.checked_mul(duration))
            .ok_or(Error::Limit)?;
        let feedback = api::PhysicalReplacementFeedback {
            decision,
            reason: request.reason,
            basis: hypothesis.basis.clone(),
            until_ms: old.map(|v| v.until_ms).unwrap_or(until),
            rule: hypothesis.rule,
            strength: hypothesis.strength,
            component_kind: kind,
            scope,
        };
        if let Some(old) = old {
            self.quality_delta(old, false, now)?;
        }
        self.quality_delta(&feedback, true, now)?;
        let Some(api::physical_step::Action::Replacement(replacement)) =
            &mut plan.steps[request.step as usize].action
        else {
            return Err(Error::Corrupt);
        };
        replacement.feedback = Some(Box::new(feedback));
        let index = request.step as usize;
        let step = step_id(&key.id, index);
        let old = self.find(&STEP, &step)?.ok_or(Error::Corrupt)?;
        let mut row = step_row(&key.id, &plan.steps[index])?;
        // A judgment about finished work does not make that work current again.
        for column in records::SETTLED {
            if let Some(value) = old.get(column.name) {
                row.insert(column.name.into(), value.clone());
            }
        }
        self.save_against(&STEP, &step, row, Some(&old))?;
        let old = self.find(&PLAN, &key.id)?.ok_or(Error::Corrupt)?;
        plan.revision = number(&self.root, "revision")?
            .checked_add(1)
            .ok_or(Error::Limit)?;
        self.amend(
            &PLAN,
            &key.id,
            &old,
            props([("revision", int(plan.revision)?)]),
        )?;
        self.audit(
            &key.id,
            &context.actor,
            "replacement.reviewed",
            plan.revision,
            now,
        )?;
        Ok((plan, hypothesis))
    }
    pub(super) fn replacement_quality(
        &self,
        context: &Context,
        request: api::PhysicalReplacementQualityQuery,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<(Vec<api::PhysicalReplacementQuality>, Option<String>)> {
        if self.root.get("restored") == Some(&Value::Bool(true)) {
            return Err(Error::RecoveryRequired);
        }
        if request.after.as_ref().is_some_and(|s| s.len() > 256) {
            return Err(Error::Invalid);
        }
        let scope = scope(context, working)?;
        // Hashing bounds the selection; asset lifecycle changes need current visibility too.
        for root in &working.roots {
            self.visible_asset(context, parse_target(Some(root))?)?;
        }
        let rows = self.query(
            "MATCH (n:OmReplacementQuality {scope:$scope}) WHERE n.expires>$now AND n.bucket>$after RETURN properties(n) AS p ORDER BY n.bucket LIMIT 26",
            params([
                ("scope", text(scope)),
                ("now", int(now)?),
                ("after", text(request.after.as_deref().unwrap_or(""))),
            ]),
        )?;
        let next = if rows.len() > 25 {
            Some(string(&rows[24], QUALITY.key)?)
        } else {
            None
        };
        let mut output = Vec::with_capacity(rows.len().min(25));
        for row in rows.iter().take(25) {
            output.push(api::PhysicalReplacementQuality {
                component_kind: i32::try_from(number(row, "component_kind")?)
                    .map_err(|_| Error::Corrupt)?,
                rule: u32::try_from(number(row, "rule")?).map_err(|_| Error::Corrupt)?,
                strength: i32::try_from(number(row, "strength")?).map_err(|_| Error::Corrupt)?,
                decision: i32::try_from(number(row, "decision")?).map_err(|_| Error::Corrupt)?,
                reason: i32::try_from(number(row, "reason")?).map_err(|_| Error::Corrupt)?,
                count: number(row, "occurrences")?,
                until_ms: number(row, "expires")?,
            });
        }
        Ok((output, next))
    }
}
