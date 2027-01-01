use super::{
    stored::INCARNATION,
    table::{Column, Table, Type, table},
    *,
};
use prost::Message;

const OPERATION_ID: Column = Column::new("operation_id", Type::Text).required();
const DIGEST: Column = Column::new("digest", Type::Bytes).required();

/// One accepted change and what is known about its effect.
pub(super) static OPERATION: Table = table!(
    "OmOperation",
    "operation_id",
    |row| Ok(if terminal(state(row)?) {
        Class::Detail
    } else {
        Class::Pending
    }),
    &[
        Column::new("asset_id", Type::Text).required().indexed(),
        INCARNATION,
        Column::new("caller", Type::Text).required(),
        Column::new("action", Type::Text).required(),
        Column::new("inventory_revision", Type::Int).required(),
        DIGEST,
        // Accepted arguments serve execution and recovery only, and leave with them.
        Column::new("arguments", Type::Bytes),
        Column::new("state", Type::Int).required(),
        Column::new("outcome", Type::Int).required(),
        Column::new("revision", Type::Int).required(),
        Column::new("at", Type::Int).required(),
        Column::new("provider_task", Type::Text),
        Column::new("settlement_rows", Type::Int),
        Column::new("settlement_bytes", Type::Int),
        // A request its account owner carries out by hand instead of a worker.
        Column::new("request_account_id", Type::Text).indexed(),
        Column::new("request_account_incarnation", Type::Text),
        Column::new("account_revision", Type::Int),
        Column::new("approved", Type::Flag),
        Column::new("owner_reported", Type::Flag),
        Column::new("expires", Type::Int),
        Column::new("pinned", Type::Flag),
    ],
);

/// An operation a worker may claim.
pub(super) static WORK: Table = table!("OmOperationWork", "operation_id", |_| Ok(Class::Work), &[]);

/// The worker last admitted to one resource. Its epoch outlives the operation.
pub(super) static LEASE: Table = table!(
    "OmOperationLease",
    "resource",
    |_| Ok(Class::Checkpoint),
    &[
        OPERATION_ID,
        // Charged at the widest supported name, so that a recovery worker is
        // never refused for the length of its own.
        Column::new("worker", Type::Text).required().reserving(256),
        Column::new("epoch", Type::Int).required(),
        Column::new("until", Type::Int).required(),
        Column::new("settled", Type::Flag).required(),
    ],
);

/// What an already accepted retry key stands for.
pub(super) static RETRY: Table = table!(
    "OmRetryCheckpoint",
    "attempt",
    |_| Ok(Class::Checkpoint),
    &[
        OPERATION_ID,
        DIGEST,
        Column::new("expires", Type::Int).required(),
    ],
);

fn operation_id(row: &Properties) -> Result<OperationId> {
    string(row, "operation_id")?
        .parse()
        .map_err(|_| Error::Corrupt)
}

fn encode_arguments(fields: &[wire::Field]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for field in fields {
        field
            .encode_length_delimited(&mut bytes)
            .map_err(|_| Error::Limit)?;
    }
    Ok(bytes)
}

/// Arguments in the order they were accepted in; none once the operation settled.
pub(super) fn arguments(row: &Properties) -> Result<Vec<wire::Field>> {
    let mut bytes = match row.get("arguments") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Binary(bytes)) => bytes.as_slice(),
        Some(_) => return Err(Error::Corrupt),
    };
    let mut fields = Vec::new();
    while !bytes.is_empty() {
        fields.push(wire::Field::decode_length_delimited(&mut bytes).map_err(|_| Error::Corrupt)?);
    }
    Ok(fields)
}

impl Tx<'_> {
    pub(super) fn operation_for_attempt(
        &self,
        caller: &str,
        retry_key: &str,
    ) -> Result<OperationId> {
        bounded(caller)?;
        bounded(retry_key)?;
        let saved = self
            .find(&RETRY, &attempt(caller, retry_key))?
            .ok_or(Error::Missing)?;
        operation_id(&saved)
    }

    /// Whether the named resource still has an unsettled operation. Without an
    /// incarnation every life of the resource counts.
    pub(super) fn has_open_operation(
        &self,
        asset: &str,
        incarnation: Option<&str>,
    ) -> Result<bool> {
        let rows = self.query(
            "MATCH (n:OmOperation {asset_id:$asset}) WHERE NOT n.state IN $settled AND ($incarnation IS NULL OR n.incarnation=$incarnation) RETURN {} AS p LIMIT 1",
            params([
                ("asset", text(asset)),
                ("incarnation", incarnation.map_or(Value::Null, text)),
                ("settled", settled_states()),
            ]),
        )?;
        Ok(!rows.is_empty())
    }

    pub(super) fn require_no_pending_operations(&self, target: AssetRef) -> Result<()> {
        let incarnation = target.incarnation.to_string();
        if self.has_open_operation(&target.asset.to_string(), Some(&incarnation))? {
            return Err(Error::UnsafeTransition);
        }
        Ok(())
    }

    /// Refuses while an account still has an unsettled request addressed to it.
    pub(super) fn require_no_account_request(&self, account: AssetRef) -> Result<()> {
        let rows = self.query(
            "MATCH (n:OmOperation {request_account_id:$account}) WHERE n.request_account_incarnation=$incarnation AND NOT n.state IN $settled RETURN {} AS p LIMIT 1",
            params([
                ("account", text(account.asset.to_string())),
                ("incarnation", text(account.incarnation.to_string())),
                ("settled", settled_states()),
            ]),
        )?;
        if rows.is_empty() {
            Ok(())
        } else {
            Err(Error::UnsafeTransition)
        }
    }
}

/// Whether the operation is a request to the owner of this account.
pub(super) fn requested_from(row: &Properties, account: AssetRef) -> bool {
    row.get("request_account_id").and_then(Value::as_str) == Some(&account.asset.to_string())
        && row
            .get("request_account_incarnation")
            .and_then(Value::as_str)
            == Some(&account.incarnation.to_string())
}

enum Change<'a> {
    Dispatch,
    Evidence {
        state: OperationState,
        outcome: EffectOutcome,
        provider_task: Option<&'a str>,
    },
}

fn digest(plan: &Plan<'_>, owner_request: bool) -> Result<[u8; 32]> {
    bounded(plan.caller)?;
    bounded(plan.retry_key)?;
    // The host adds this namespace; the external action retains its full token budget.
    let action = if owner_request {
        plan.action.strip_prefix("owner.").ok_or(Error::Invalid)?
    } else {
        plan.action
    };
    if !token(action) || plan.arguments.len() > 64 {
        return Err(Error::Invalid);
    }
    let mut sorted = BTreeMap::new();
    for field in plan.arguments {
        if !token(&field.name) || sorted.insert(&field.name, field).is_some() {
            return Err(Error::Invalid);
        }
        match &field.value {
            Some(field::Value::Text(v)) if v.len() <= 4096 => {}
            Some(field::Value::Integer(_) | field::Value::Flag(_) | field::Value::Clear(0)) => {}
            _ => return Err(Error::Invalid),
        }
    }
    let mut hash = Sha256::new();
    hash.update(b"omloom/accepted-plan/v1");
    for value in [
        &plan.target.asset.to_string(),
        &plan.target.incarnation.to_string(),
        plan.caller,
        plan.action,
    ] {
        hash_part(&mut hash, value.as_bytes());
    }
    hash.update(plan.inventory_revision.to_be_bytes());
    hash.update(plan.expires_at_ms.to_be_bytes());
    for (_, field) in sorted {
        hash_field(&mut hash, field)?;
    }
    Ok(hash.finalize().into())
}
fn attempt(caller: &str, retry_key: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"omloom/retry/v1");
    hash.update((caller.len() as u64).to_be_bytes());
    hash.update(caller);
    hash.update(retry_key);
    hex(&hash.finalize())
}
pub(super) fn state(p: &Properties) -> Result<OperationState> {
    OperationState::try_from(number(p, "state")? as i32).map_err(|_| Error::Corrupt)
}
fn outcome(p: &Properties) -> Result<EffectOutcome> {
    EffectOutcome::try_from(number(p, "outcome")? as i32).map_err(|_| Error::Corrupt)
}
const SETTLED: [OperationState; 3] = [
    OperationState::Succeeded,
    OperationState::Failed,
    OperationState::Cancelled,
];
pub(super) fn terminal(s: OperationState) -> bool {
    SETTLED.contains(&s)
}
fn settled_states() -> Value {
    Value::Array(
        SETTLED
            .into_iter()
            .map(|state| Value::Int(i64::from(state as i32)))
            .collect(),
    )
}
fn lease_key(target: AssetRef) -> String {
    format!("{}/{}", target.asset, target.incarnation)
}

fn audit_capacity(subject: &str) -> Result<u64> {
    audit::AUDIT.charge(&audit::entry(
        subject,
        &"x".repeat(256),
        "operation.reconciling",
        i64::MAX as u64,
        0,
    )?)
}

fn reserve_settlement(tx: &mut Tx<'_>, id: OperationId, operation: &mut Properties) -> Result<()> {
    // The stored type sizes its own largest supported terminal record.
    // No placeholder payload is persisted; only the reservation's count/bytes.
    let mut terminal = operation.clone();
    terminal.remove("arguments");
    terminal.insert("operation_id".into(), text(id.to_string()));
    terminal.insert("provider_task".into(), text("x".repeat(256)));
    let bytes = OPERATION
        .charge(&terminal)?
        .checked_add(
            audit_capacity(&operation_key(id))?
                .checked_mul(2)
                .ok_or(Error::Limit)?,
        )
        .ok_or(Error::Limit)?;
    tx.settlement_reservation(
        crate::Budget { rows: 0, bytes: 0 },
        crate::Budget { rows: 3, bytes },
    )?;
    operation.insert("settlement_rows".into(), int(3)?);
    operation.insert("settlement_bytes".into(), int(bytes)?);
    Ok(())
}

fn resize_settlement(
    tx: &mut Tx<'_>,
    key: &str,
    operation: &mut Properties,
    rows: u64,
) -> Result<()> {
    let old = crate::Budget {
        rows: number(operation, "settlement_rows")?,
        bytes: number(operation, "settlement_bytes")?,
    };
    if !(2..=3).contains(&old.rows) || !matches!(rows, 0 | 2 | 3) {
        return Err(Error::Corrupt);
    }
    if old.rows == rows {
        return Ok(());
    }
    let bytes = if rows == 0 {
        0
    } else if rows > old.rows {
        old.bytes
            .checked_add(audit_capacity(key)?)
            .ok_or(Error::Limit)?
    } else {
        old.bytes
            .checked_sub(audit_capacity(key)?)
            .ok_or(Error::Corrupt)?
    };
    tx.settlement_reservation(old, crate::Budget { rows, bytes })?;
    if rows == 0 {
        operation.remove("settlement_rows");
        operation.remove("settlement_bytes");
    } else {
        operation.insert("settlement_rows".into(), int(rows)?);
        operation.insert("settlement_bytes".into(), int(bytes)?);
    }
    Ok(())
}

impl Store {
    /// Persist confirmed arguments, retry checkpoint, initial work and audit in
    /// one transaction. Reusing a key with a changed plan never creates work.
    pub fn accept(&self, plan: &Plan<'_>, now: u64) -> Result<OperationId> {
        let mut tx = self.begin()?;
        let id = tx.accept_plan(plan, now, None)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn operation(&self, id: OperationId) -> Result<DurableOperation> {
        let tx = self.begin()?;
        let result = tx.operation(id)?;
        tx.commit()?;
        Ok(result)
    }
}

impl Tx<'_> {
    pub(super) fn operation(&self, id: OperationId) -> Result<DurableOperation> {
        let p = self
            .find(&OPERATION, &id.to_string())?
            .ok_or(Error::Missing)?;
        Ok(DurableOperation {
            id,
            target: stored::resource(&p)?,
            state: state(&p)?,
            outcome: outcome(&p)?,
            revision: number(&p, "revision")?,
            provider_task: p
                .get("provider_task")
                .and_then(Value::as_str)
                .map(str::to_owned),
            action: string(&p, "action")?,
            caller: string(&p, "caller")?,
            inventory_revision: number(&p, "inventory_revision")?,
            plan_digest: stored_digest(&p)?,
            arguments: arguments(&p)?,
        })
    }

    // Account-bound requests share admission/retry/recovery with operations,
    // but have no work item and cannot be claimed by an executor.
    pub(super) fn accept_plan(
        &mut self,
        plan: &Plan<'_>,
        now: u64,
        account: Option<(AssetRef, u64)>,
    ) -> Result<OperationId> {
        int(now)?;
        int(plan.expires_at_ms)?;
        if now >= plan.expires_at_ms {
            return Err(Error::Expired);
        }
        let hash = digest(plan, account.is_some())?;
        let attempt = attempt(plan.caller, plan.retry_key);
        self.require_unfenced()?;
        if let Some(saved) = self.find(&RETRY, &attempt)? {
            if now >= number(&saved, "expires")? {
                return Err(Error::Expired);
            }
            if stored_digest(&saved)? != hash {
                return Err(Error::Conflict);
            }
            let id = operation_id(&saved)?;
            let operation = self
                .find(&OPERATION, &id.to_string())?
                .ok_or(Error::Missing)?;
            match account {
                Some((account, revision))
                    if requested_from(&operation, account)
                        && operation.get("account_revision") == Some(&int(revision)?) => {}
                None if !operation.contains_key("request_account_id") => {}
                _ => return Err(Error::Conflict),
            }
            return Ok(id);
        }
        let asset = self.asset(plan.target)?;
        if number(&asset, "revision")? != plan.inventory_revision
            || number(&asset, "adoption")? != wire::Adoption::Adopted as u64
        {
            return Err(Error::Conflict);
        }
        let id = OperationId::generate();
        let mut operation = stored::resource_props(plan.target);
        if !plan.arguments.is_empty() {
            operation.insert(
                "arguments".into(),
                Value::Binary(encode_arguments(plan.arguments)?),
            );
        }
        operation.extend(props([
            ("caller", text(plan.caller)),
            ("action", text(plan.action)),
            ("inventory_revision", int(plan.inventory_revision)?),
            ("digest", digest_value(hash)),
            (
                "state",
                int(if account.is_some() {
                    OperationState::Blocked
                } else {
                    OperationState::Queued
                } as u64)?,
            ),
            ("outcome", int(EffectOutcome::NotSent as u64)?),
            ("revision", int(1)?),
            ("at", int(now)?),
        ]));
        if let Some((account, revision)) = account {
            operation.extend(props([
                ("request_account_id", text(account.asset.to_string())),
                (
                    "request_account_incarnation",
                    text(account.incarnation.to_string()),
                ),
                ("account_revision", int(revision)?),
                ("approved", Value::Bool(false)),
                ("owner_reported", Value::Bool(false)),
                ("expires", int(plan.expires_at_ms)?),
            ]));
        }
        reserve_settlement(self, id, &mut operation)?;
        let key = id.to_string();
        self.save_against(&OPERATION, &key, operation, None)?;
        self.save_against(
            &RETRY,
            &attempt,
            props([
                ("operation_id", text(&key)),
                ("digest", digest_value(hash)),
                ("expires", int(plan.expires_at_ms)?),
            ]),
            None,
        )?;
        // This outbox is the local durable work consumer, not future webhooks.
        if account.is_none() {
            self.save_against(&WORK, &key, Properties::new(), None)?;
        }
        self.audit(
            &operation_key(id),
            plan.caller,
            "operation.accepted",
            1,
            now,
        )?;
        Ok(id)
    }
}

impl Store {
    /// Claiming unknown in-flight work is reconciliation only. It cannot reset
    /// effect knowledge or turn an expired lease into permission to resend.
    pub fn claim(&self, id: OperationId, worker: &str, now: u64, until: u64) -> Result<Lease> {
        bounded(worker)?;
        int(now)?;
        int(until)?;
        if until <= now {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin()?;
        tx.require_unfenced()?;
        let key = id.to_string();
        let accepted = tx.find(&OPERATION, &key)?.ok_or(Error::Missing)?;
        if terminal(state(&accepted)?) || accepted.contains_key("request_account_id") {
            return Err(Error::UnsafeTransition);
        }
        let lease_key = lease_key(stored::resource(&accepted)?);
        let prior = tx.find(&LEASE, &lease_key)?;
        if let Some(p) = &prior {
            if p.get("settled") != Some(&Value::Bool(true)) && number(p, "until")? > now {
                return Err(Error::Conflict);
            }
            let previous = string(p, "operation_id")?;
            if previous != key {
                if let Some(in_flight) = tx.find(&OPERATION, &previous)? {
                    if outcome(&in_flight)? == EffectOutcome::Unknown {
                        return Err(Error::Conflict);
                    }
                } else {
                    // Missing detail is not proof that a previously admitted
                    // effect resolved. Only a settled lease checkpoint is.
                    if p.get("settled") != Some(&Value::Bool(true)) {
                        return Err(Error::Conflict);
                    }
                }
            }
        }
        let epoch = prior
            .as_ref()
            .map(|p| number(p, "epoch"))
            .transpose()?
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(Error::Limit)?;
        tx.save_against(
            &LEASE,
            &lease_key,
            props([
                ("operation_id", text(&key)),
                ("worker", text(worker)),
                ("epoch", int(epoch)?),
                ("until", int(until)?),
                ("settled", Value::Bool(false)),
            ]),
            prior.as_ref(),
        )?;
        // An unchanged reconciliation state needs no duplicate event. The lease
        // itself durably records ownership, even when optional audit space is full.
        if outcome(&accepted)? == EffectOutcome::Unknown
            && state(&accepted)? != OperationState::Reconciling
        {
            let subject = operation_key(id);
            let mut operation = accepted.clone();
            resize_settlement(&mut tx, &subject, &mut operation, 2)?;
            operation.insert("state".into(), int(OperationState::Reconciling as u64)?);
            let revision = number(&operation, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?;
            operation.insert("revision".into(), int(revision)?);
            tx.save_against(&OPERATION, &key, operation, Some(&accepted))?;
            tx.audit(&subject, worker, "operation.reconciling", revision, now)?;
        }
        tx.commit()?;
        Ok(Lease {
            operation: id,
            worker: worker.into(),
            epoch,
            until_ms: until,
        })
    }

    /// Commit the uncertainty marker before the executor can perform external I/O.
    /// The caller still owns current SID authorization and provider preconditions.
    pub fn prepare_dispatch(&self, lease: &Lease, expected: u64, now: u64) -> Result<u64> {
        self.transition(lease, expected, Change::Dispatch, now)
    }
    /// Record provider evidence under the current fence. This never sends I/O.
    pub fn reconcile(
        &self,
        lease: &Lease,
        expected: u64,
        next: OperationState,
        effect: EffectOutcome,
        provider_task: Option<&str>,
        now: u64,
    ) -> Result<u64> {
        self.transition(
            lease,
            expected,
            Change::Evidence {
                state: next,
                outcome: effect,
                provider_task,
            },
            now,
        )
    }
    fn transition(
        &self,
        lease: &Lease,
        expected: u64,
        change: Change<'_>,
        now: u64,
    ) -> Result<u64> {
        let (next, effect, provider_task, dispatch) = match change {
            Change::Dispatch => (OperationState::Running, EffectOutcome::Unknown, None, true),
            Change::Evidence {
                state,
                outcome,
                provider_task,
            } => (state, outcome, provider_task, false),
        };
        int(now)?;
        if let Some(task) = provider_task {
            bounded(task)?;
        }
        let mut tx = self.begin()?;
        tx.require_unfenced()?;
        let key = lease.operation.to_string();
        let subject = operation_key(lease.operation);
        let accepted = tx.find(&OPERATION, &key)?.ok_or(Error::Missing)?;
        let mut operation = accepted.clone();
        let lease_key = lease_key(stored::resource(&operation)?);
        let persisted = tx.find(&LEASE, &lease_key)?.ok_or(Error::Conflict)?;
        if number(&persisted, "epoch")? != lease.epoch
            || persisted.get("operation_id").and_then(Value::as_str) != Some(&key)
            || persisted.get("worker") != Some(&text(&lease.worker))
            || number(&persisted, "until")? <= now
            || number(&operation, "revision")? != expected
        {
            return Err(Error::Conflict);
        }
        let old = state(&operation)?;
        let old_effect = outcome(&operation)?;
        if let Some(task) = provider_task
            && let Some(saved) = operation.get("provider_task")
            && saved.as_str().ok_or(Error::Corrupt)? != task
        {
            return Err(Error::Conflict);
        }
        if terminal(old) {
            return Err(Error::UnsafeTransition);
        }
        if dispatch {
            if old != OperationState::Queued || old_effect != EffectOutcome::NotSent {
                return Err(Error::UnsafeTransition);
            }
            let asset = tx.asset(stored::resource(&operation)?)?;
            if number(&asset, "revision")? != number(&operation, "inventory_revision")? {
                return Err(Error::Conflict);
            }
        } else {
            // Effect knowledge is monotonic and separate from execution success.
            let knowledge = match old_effect {
                EffectOutcome::Unknown => matches!(
                    effect,
                    EffectOutcome::Unknown
                        | EffectOutcome::Confirmed
                        | EffectOutcome::ConfirmedNoEffect
                ),
                EffectOutcome::NotSent
                | EffectOutcome::Confirmed
                | EffectOutcome::ConfirmedNoEffect => effect == old_effect,
                EffectOutcome::Unspecified => false,
            };
            let valid = knowledge
                && match next {
                    OperationState::Reconciling | OperationState::NeedsAttention => {
                        matches!(
                            effect,
                            EffectOutcome::Unknown
                                | EffectOutcome::Confirmed
                                | EffectOutcome::ConfirmedNoEffect
                        )
                    }
                    OperationState::Succeeded => effect == EffectOutcome::Confirmed,
                    OperationState::Failed => {
                        matches!(
                            effect,
                            EffectOutcome::Confirmed | EffectOutcome::ConfirmedNoEffect
                        ) || (effect == EffectOutcome::NotSent && old == OperationState::Queued)
                    }
                    OperationState::Cancelled => {
                        effect == EffectOutcome::ConfirmedNoEffect
                            || (effect == EffectOutcome::NotSent && old == OperationState::Queued)
                    }
                    _ => false,
                };
            if !valid
                || (effect == EffectOutcome::NotSent
                    && (provider_task.is_some() || operation.contains_key("provider_task")))
            {
                return Err(Error::UnsafeTransition);
            }
        }
        let revision = expected.checked_add(1).ok_or(Error::Limit)?;
        if terminal(next) {
            resize_settlement(&mut tx, &subject, &mut operation, 0)?;
            // Terminal arguments no longer serve recovery; keep the summary and
            // retry checkpoint, rather than retaining the whole accepted request.
            operation.remove("arguments");
        } else if next == OperationState::Reconciling
            || (next == OperationState::NeedsAttention && effect != EffectOutcome::Unknown)
        {
            resize_settlement(&mut tx, &subject, &mut operation, 2)?;
        } else if next == OperationState::NeedsAttention {
            resize_settlement(&mut tx, &subject, &mut operation, 3)?;
        }
        operation.insert("state".into(), int(next as u64)?);
        operation.insert("outcome".into(), int(effect as u64)?);
        operation.insert("revision".into(), int(revision)?);
        operation.insert("at".into(), int(now)?);
        if let Some(task) = provider_task {
            operation.insert("provider_task".into(), text(task));
        }
        tx.save_against(&OPERATION, &key, operation, Some(&accepted))?;
        tx.audit(
            &subject,
            &lease.worker,
            "operation.transition",
            revision,
            now,
        )?;
        if terminal(next) {
            let mut settled = persisted.clone();
            settled.insert("settled".into(), Value::Bool(true));
            tx.save_against(&LEASE, &lease_key, settled, Some(&persisted))?;
            tx.remove(&WORK, &key)?;
        }
        tx.commit()?;
        Ok(revision)
    }

    /// One bounded durable-work page, ordered by operation ID. Resume after the
    /// last returned ID even if that operation remains unresolved or is removed.
    /// Restart at None after reaching an empty page to discover newly queued work.
    /// A returned ID is not a dispatch grant.
    pub fn pending(&self, after: Option<OperationId>) -> Result<Vec<OperationId>> {
        let tx = self.begin()?;
        let after = after.map_or_else(String::new, |id| id.to_string());
        let rows = tx.query(
            "MATCH (n:OmOperationWork) WHERE n.operation_id>$after RETURN properties(n) AS p, n.operation_id AS ordering ORDER BY ordering LIMIT $limit",
            params([
                ("after", text(after)),
                ("limit", int(u64::from(self.policy.batch_rows))?),
            ]),
        )?;
        let result = rows.iter().map(operation_id).collect::<Result<_>>()?;
        tx.commit()?;
        Ok(result)
    }
}

pub(super) fn strip_envelope(p: &mut Properties) {
    for key in ["key", "parent", "class", "size"] {
        p.remove(key);
    }
}
