use super::*;
use crate::disk::table::{Column, Table, Type, table};
use api::{AccountCapability as Capability, AccountLinkKind as LinkKind};

mod request_preparation;

/// Equal for one subject of one issuer, which only one account may describe.
const IDENTITY: Column = Column::new("identity", Type::Text).required().indexed();

/// What is known about an account at its provider. Secrets stay with the credential
/// provider; only the reference to a binding is kept.
pub(in crate::disk) static ACCOUNT: Table = table!(
    "OmExternalAccount",
    "asset_id",
    |_| Ok(Class::Inventory),
    &[
        stored::INCARNATION,
        IDENTITY,
        Column::new("issuer", Type::Text).required(),
        Column::new("subject", Type::Text).required(),
        Column::new("account_kind", Type::Int).required(),
        Column::new("delegation", Type::Int).required(),
        Column::new("login", Type::Text),
        Column::new("sender", Type::Text),
        Column::new("sender_kind", Type::Int),
        Column::new("credential_binding_id", Type::Text),
        Column::new("recovery_route", Type::Text),
        Column::new("recovery_route_kind", Type::Int),
    ],
);

const ACCOUNT_ID: Column = Column::new("account_id", Type::Text).required().indexed();
const LINK_KIND: Column = Column::new("link_kind", Type::Int).required();

/// A resource an account serves, is reached through, or manages.
pub(in crate::disk) static ACCOUNT_LINK: Table = table!(
    "OmAccountLink",
    "link_id",
    |_| Ok(Class::Inventory),
    &[
        ACCOUNT_ID,
        LINK_KIND,
        stored::ASSET_ID.indexed(),
        stored::INCARNATION,
    ],
);

const MAX_LINKS: usize = 32;

const METADATA_FIELDS: [&str; 8] = [
    "issuer",
    "subject",
    "account_kind",
    "delegation",
    "login",
    "sender",
    "credential_binding_id",
    "recovery_route",
];
const CAPABILITIES: [(Capability, &str); 8] = [
    (Capability::ShareReference, "account.share"),
    (Capability::WorkloadUse, "account.use"),
    (Capability::RevealSecret, "account.reveal"),
    (Capability::Rotate, "account.rotate"),
    (Capability::Delegate, "account.delegate"),
    (Capability::RequestChange, "account.request"),
    (Capability::ApproveChange, "account.approve"),
    (Capability::ExecuteChange, "account.execute"),
];
fn permitted(context: &Context, account: AssetRef, field: &str, write: bool) -> bool {
    context.field(
        account,
        wire::AssetKind::ProviderAccount as i32,
        field,
        write,
    )
}
fn link_id(account: AssetRef, kind: LinkKind, target: AssetRef) -> String {
    format!("{}/{}/{}", account.asset, kind as i32, target.asset)
}
fn metadata_props(account: AssetRef, metadata: &api::AccountMetadata) -> Result<Properties> {
    if !matches!(
        api::LocatorKind::try_from(metadata.sender_kind),
        Ok(api::LocatorKind::Unspecified | api::LocatorKind::Email | api::LocatorKind::Domain)
    ) {
        return Err(Error::field("sender_kind", FieldReason::UnknownChoice));
    }
    responsibility::bounded_value("issuer", &metadata.issuer, 256)?;
    responsibility::bounded_value("subject", &metadata.subject, 256)?;
    for (name, value, kind) in [
        ("sender", &metadata.sender, metadata.sender_kind),
        (
            "recovery_route",
            &metadata.recovery_route,
            metadata.recovery_route_kind,
        ),
    ] {
        if let Some(value) = value {
            typed_values::locator(name, kind, value)?;
        } else if kind != api::LocatorKind::Unspecified as i32 {
            return Err(Error::field(name, FieldReason::Required));
        }
    }
    if !matches!(
        api::ExternalAccountKind::try_from(metadata.kind),
        Ok(api::ExternalAccountKind::Administration | api::ExternalAccountKind::Programmatic)
    ) || api::AccountDelegation::try_from(metadata.delegation).is_err()
    {
        return Err(Error::Invalid);
    }
    let mut data = stored::resource_props(account);
    data.extend(props([
        (IDENTITY.name, text(identity(metadata))),
        ("issuer", text(&metadata.issuer)),
        ("subject", text(&metadata.subject)),
        ("account_kind", int(metadata.kind as u64)?),
        ("delegation", int(metadata.delegation as u64)?),
    ]));
    if metadata.sender_kind != api::LocatorKind::Unspecified as i32 {
        data.insert("sender_kind".into(), int(metadata.sender_kind as u64)?);
    }
    if metadata.recovery_route_kind != api::LocatorKind::Unspecified as i32 {
        data.insert(
            "recovery_route_kind".into(),
            int(metadata.recovery_route_kind as u64)?,
        );
    }
    for (name, value, max) in [
        ("login", &metadata.login, 256),
        ("sender", &metadata.sender, 256),
        ("credential_binding_id", &metadata.credential_binding_id, 36),
        ("recovery_route", &metadata.recovery_route, 512),
    ] {
        if let Some(value) = value {
            responsibility::bounded_value(name, value, max)?;
            if name == "credential_binding_id" {
                value
                    .parse::<AuthorityId>()
                    .map_err(|_| Error::field(name, FieldReason::InvalidReference))?;
            }
            data.insert(name.into(), text(value));
        }
    }
    Ok(data)
}
fn identity(metadata: &api::AccountMetadata) -> String {
    let mut hash = Sha256::new();
    for value in [&metadata.issuer, &metadata.subject] {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    base16ct::lower::encode_string(&hash.finalize())
}

impl Store {
    pub(super) fn workspace_account(
        &self,
        context: &Context,
        request: api::ExternalAccount,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let account = parse_target(request.target.as_ref())?;
        let writing =
            request.metadata.is_some() || !request.add.is_empty() || !request.remove.is_empty();
        if request.add.len() + request.remove.len() > 32
            || (!writing && request.expected.is_some())
            || (writing && request.requests_cursor.is_some())
        {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin()?;
        let selection = tx.selection(context, working, writing)?;
        selection.contains(account, &tx)?;
        let row = tx.visible_asset(context, account)?;
        if number(&row, "kind")? != wire::AssetKind::ProviderAccount as u64 {
            return Err(Error::Invalid);
        }
        if writing
            && (request.expected != Some(number(&row, "revision")?)
                || working.expected != Some(number(&tx.root, "revision")?))
        {
            return Err(Error::Conflict);
        }
        if (!request.add.is_empty() || !request.remove.is_empty())
            && !permitted(context, account, "account.bindings", true)
        {
            return Err(Error::Denied);
        }
        if !request.add.is_empty() {
            let mut keys = tx
                .account_links(account)?
                .iter()
                .map(|row| string(row, ACCOUNT_LINK.key))
                .collect::<Result<BTreeSet<_>>>()?;
            for link in &request.remove {
                let kind = LinkKind::try_from(link.kind).map_err(|_| Error::Invalid)?;
                if kind == LinkKind::Unspecified {
                    return Err(Error::Invalid);
                }
                keys.remove(&link_id(account, kind, parse_target(link.target.as_ref())?));
            }
            for link in &request.add {
                let kind = LinkKind::try_from(link.kind).map_err(|_| Error::Invalid)?;
                if kind == LinkKind::Unspecified {
                    return Err(Error::Invalid);
                }
                keys.insert(link_id(account, kind, parse_target(link.target.as_ref())?));
            }
            if keys.len() > MAX_LINKS {
                return Err(Error::Limit);
            }
        }
        let mut changed = false;
        if let Some(metadata) = &request.metadata {
            let data = metadata_props(account, metadata)?;
            let key = asset_key(account);
            let old = tx.find(&ACCOUNT, &key)?;
            for field in METADATA_FIELDS {
                let discriminator = match field {
                    "sender" => Some("sender_kind"),
                    "recovery_route" => Some("recovery_route_kind"),
                    _ => None,
                };
                if !data.contains_key(field)
                    && old.as_ref().is_some_and(|row| row.contains_key(field))
                    && !permitted(context, account, field, false)
                {
                    return Err(Error::Denied);
                }
                if (old.as_ref().and_then(|r| r.get(field)) != data.get(field)
                    || discriminator
                        .is_some_and(|key| old.as_ref().and_then(|r| r.get(key)) != data.get(key)))
                    && !permitted(context, account, field, true)
                {
                    return Err(Error::Denied);
                }
            }
            // The installation admits one change at a time, so an identity found
            // free here is still free when this transaction commits.
            let taken = match &old {
                Some(old) => old.get(IDENTITY.name) != data.get(IDENTITY.name),
                None => !tx
                    .find_by(&ACCOUNT, &IDENTITY, string(&data, IDENTITY.name)?)?
                    .is_empty(),
            };
            if taken {
                return Err(Error::Conflict);
            }
            changed |= tx.save_against(&ACCOUNT, &key, data, old.as_ref())?;
        }
        let mut edited = BTreeSet::new();
        for (links, removing) in [(&request.add, false), (&request.remove, true)] {
            if !links.is_empty() && !permitted(context, account, "account.bindings", true) {
                return Err(Error::Denied);
            }
            for link in links {
                let target = parse_target(link.target.as_ref())?;
                selection.contains(target, &tx)?;
                let kind = LinkKind::try_from(link.kind).map_err(|_| Error::Invalid)?;
                if kind == LinkKind::Unspecified
                    || !edited.insert((link.kind, target))
                    || target == account
                {
                    return Err(Error::Invalid);
                }
                let endpoint = tx.visible_asset(context, target)?;
                let endpoint_kind = number(&endpoint, "kind")? as i32;
                if !context.field(target, endpoint_kind, "account.bindings", true) {
                    return Err(Error::Denied);
                }
                let valid = match kind {
                    LinkKind::Service => endpoint_kind == wire::AssetKind::Service as i32,
                    LinkKind::Endpoint => endpoint_kind == wire::AssetKind::Interface as i32,
                    LinkKind::Consumer => matches!(
                        wire::AssetKind::try_from(endpoint_kind),
                        Ok(wire::AssetKind::Service
                            | wire::AssetKind::VirtualMachine
                            | wire::AssetKind::Device
                            | wire::AssetKind::SoftwareInstallation
                            | wire::AssetKind::Workload
                            | wire::AssetKind::Container)
                    ),
                    LinkKind::ManagedResource => {
                        endpoint_kind != wire::AssetKind::ProviderAccount as i32
                    }
                    LinkKind::Unspecified => false,
                };
                if !valid {
                    return Err(Error::Invalid);
                }
                let key = link_id(account, kind, target);
                let old = tx.find(&ACCOUNT_LINK, &key)?;
                if removing {
                    if let Some(old) = old {
                        tx.remove_against(&ACCOUNT_LINK, &key, &old)?;
                        changed = true;
                    }
                } else {
                    let mut data = stored::resource_props(target);
                    data.extend(props([
                        (ACCOUNT_ID.name, text(asset_key(account))),
                        (LINK_KIND.name, int(link.kind as u64)?),
                    ]));
                    changed |= tx.save_against(&ACCOUNT_LINK, &key, data, old.as_ref())?;
                }
            }
        }
        if changed {
            tx.workspace_advance(account, &context.actor, "account.accepted", now)?;
        }
        let mut state = tx.account_state(context, account, request.requests_cursor.as_deref())?;
        state.revision = tx.commit()?;
        Ok(reply(api::reply::Result::ExternalAccount(state)))
    }

    pub(super) fn workspace_owner_request(
        &self,
        context: &Context,
        request: api::OwnerRequest,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        use api::OwnerRequestAction as Action;
        let action = Action::try_from(request.action).map_err(|_| Error::Invalid)?;
        if action == Action::Unspecified {
            return Err(Error::Invalid);
        }
        if action == Action::Prepare {
            return self.prepare_owner_request(context, request, working);
        }
        if request.preparation_cursor.is_some() {
            return Err(Error::Invalid);
        }
        let property_create =
            action == Action::Create && request.change == request_preparation::PROPERTY_CHANGE;
        let mut tx = self.begin()?;
        let result =
            Self::owner_request_transaction(&mut tx, context, request, working, now, action)
                .map_err(|error| {
                    if property_create {
                        Error::Rejected(Box::new(error))
                    } else {
                        error
                    }
                })?;
        tx.commit()?;
        Ok(result)
    }

    fn owner_request_transaction(
        tx: &mut Tx<'_>,
        context: &Context,
        request: api::OwnerRequest,
        working: &api::WorkingContext,
        now: u64,
        action: api::OwnerRequestAction,
    ) -> Result<api::Reply> {
        use api::OwnerRequestAction as Action;
        let writing = matches!(action, Action::Create | Action::Approve | Action::Report);
        let property_create =
            action == Action::Create && request.change == request_preparation::PROPERTY_CHANGE;
        let account = parse_target(request.account.as_ref())?;
        if property_create {
            let target = parse_target(request.target.as_ref())?;
            request_preparation::select_pair(
                tx,
                context,
                working,
                Some(account),
                Some(target),
                writing,
            )?;
        } else if action != Action::Lookup {
            tx.selection(context, working, writing)?
                .contains(account, tx)?;
        }
        let account_row = tx.visible_asset(context, account)?;
        if number(&account_row, "kind")? != wire::AssetKind::ProviderAccount as u64 {
            return Err(Error::Invalid);
        }
        if !permitted(context, account, "account.requests", false) {
            return Err(Error::Denied);
        }
        if writing
            && (request.account_revision != Some(number(&account_row, "revision")?)
                || working.expected != Some(number(&tx.root, "revision")?))
        {
            return Err(Error::Conflict);
        }
        let id = if action == Action::Create {
            if request.operation_id.is_some()
                || request.expected.is_some()
                || request.reported_outcome != wire::EffectOutcome::Unspecified as i32
            {
                return Err(Error::Invalid);
            }
            if !permitted(context, account, "account.request", true) {
                return Err(Error::Denied);
            }
            let target = parse_target(request.target.as_ref())?;
            let target_row = tx.visible_asset(context, target)?;
            let target_kind = number(&target_row, "kind")? as i32;
            if !context.field(target, target_kind, "account.request", true) {
                return Err(Error::Denied);
            }
            responsibility::bounded_value("change", &request.change, 64)?;
            if !token(&request.change) || request.arguments.len() > MAX_FIELDS {
                return Err(Error::Invalid);
            }
            if property_create {
                request_preparation::validate_property_permissions(
                    context,
                    account,
                    target,
                    target_kind,
                    &request.arguments,
                )?;
            }
            tx.require_managed(account, target)?;
            let metadata = tx
                .find(&ACCOUNT, &asset_key(account))?
                .ok_or(Error::Incomplete)?;
            if number(&metadata, "delegation")? != api::AccountDelegation::OwnerOnly as u64 {
                return Err(Error::Incomplete);
            }
            for argument in &request.arguments {
                if !context.field(target, target_kind, &argument.name, true) {
                    return Err(Error::Denied);
                }
                tx.validate_field(target_kind, argument)?;
            }
            let change = format!("owner.{}", request.change);
            let plan = Plan {
                target,
                inventory_revision: request.target_revision.ok_or(Error::Invalid)?,
                caller: &context.actor,
                action: &change,
                arguments: &request.arguments,
                retry_key: &request.retry_key,
                expires_at_ms: request.expires_at_ms,
            };
            tx.accept_plan(
                &plan,
                now,
                Some((account, number(&account_row, "revision")?)),
            )?
        } else if action == Action::Lookup {
            if request.operation_id.is_some()
                || request.target.is_some()
                || request.target_revision.is_some()
                || request.account_revision.is_some()
                || request.expected.is_some()
                || request.reported_outcome != wire::EffectOutcome::Unspecified as i32
                || !request.change.is_empty()
                || !request.arguments.is_empty()
                || request.expires_at_ms != 0
            {
                return Err(Error::Invalid);
            }
            tx.operation_for_attempt(&context.actor, &request.retry_key)?
        } else {
            if request.target.is_some()
                || request.target_revision.is_some()
                || !request.change.is_empty()
                || !request.arguments.is_empty()
                || !request.retry_key.is_empty()
                || request.expires_at_ms != 0
            {
                return Err(Error::Invalid);
            }
            request
                .operation_id
                .as_ref()
                .ok_or(Error::Invalid)?
                .parse::<OperationId>()
                .map_err(|_| Error::Invalid)?
        };
        let key = id.to_string();
        let mut operation = tx
            .find(&operations::OPERATION, &key)?
            .ok_or(Error::Missing)?;
        if !operations::requested_from(&operation, account) {
            return Err(Error::Denied);
        }
        let target = stored::resource(&operation)?;
        if action == Action::Lookup {
            if string(&operation, "action")?.strip_prefix("owner.")
                == Some(request_preparation::PROPERTY_CHANGE)
            {
                // Recovery uses the accepted target and current disclosure rights,
                // even if the original admission basis has changed.
                request_preparation::select_pair(
                    tx,
                    context,
                    working,
                    Some(account),
                    Some(target),
                    false,
                )?;
            } else {
                tx.selection(context, working, false)?
                    .contains(account, tx)?;
            }
        }
        let target_row = tx.visible_asset(context, target)?;
        if !context.field(
            target,
            number(&target_row, "kind")? as i32,
            "account.requests",
            false,
        ) {
            return Err(Error::Denied);
        }
        let target_kind = number(&target_row, "kind")? as i32;
        let mut arguments = operations::arguments(&operation)?;
        let accepted = arguments.len();
        arguments.retain(|argument| context.field(target, target_kind, &argument.name, false));
        let arguments_complete = arguments.len() == accepted;
        if !arguments_complete && matches!(action, Action::Approve | Action::Report) {
            return Err(Error::Denied);
        }
        if action == Action::Approve || action == Action::Report {
            if request.expected != Some(number(&operation, "revision")?)
                || request.account_revision != Some(number(&operation, "account_revision")?)
                || number(&target_row, "revision")? != number(&operation, "inventory_revision")?
            {
                return Err(Error::Conflict);
            }
            let field = if action == Action::Approve {
                "account.approve"
            } else {
                "account.execute"
            };
            if !permitted(context, account, field, true)
                || !context.field(target, number(&target_row, "kind")? as i32, field, true)
            {
                return Err(Error::Denied);
            }
            if action == Action::Approve
                && request.reported_outcome != wire::EffectOutcome::Unspecified as i32
            {
                return Err(Error::Invalid);
            }
            if action == Action::Approve && now >= number(&operation, "expires")? {
                return Err(Error::Expired);
            }
            let mut data = operation.clone();
            let event = if action == Action::Approve {
                data.insert("approved".into(), Value::Bool(true));
                "owner-request.approved"
            } else {
                if operation.get("approved") != Some(&Value::Bool(true)) {
                    return Err(Error::UnsafeTransition);
                }
                if !matches!(
                    wire::EffectOutcome::try_from(request.reported_outcome),
                    Ok(wire::EffectOutcome::Unknown
                        | wire::EffectOutcome::Confirmed
                        | wire::EffectOutcome::ConfirmedNoEffect)
                ) {
                    return Err(Error::Invalid);
                }
                if operation.get("owner_reported") == Some(&Value::Bool(true)) {
                    let previous =
                        wire::EffectOutcome::try_from(number(&operation, "outcome")? as i32)
                            .map_err(|_| Error::Corrupt)?;
                    // An uncertain owner assertion may be refined, but definite effects cannot be contradicted.
                    if previous != wire::EffectOutcome::Unknown
                        && previous as i32 != request.reported_outcome
                    {
                        return Err(Error::UnsafeTransition);
                    }
                }
                data.insert("owner_reported".into(), Value::Bool(true));
                data.insert("state".into(), int(OperationState::NeedsAttention as u64)?);
                data.insert("outcome".into(), int(request.reported_outcome as u64)?);
                "owner-request.reported"
            };
            if data != operation {
                let revision = number(&operation, "revision")?
                    .checked_add(1)
                    .ok_or(Error::Limit)?;
                data.insert("revision".into(), int(revision)?);
                tx.save_against(&operations::OPERATION, &key, data.clone(), Some(&operation))?;
                tx.audit(&operation_key(id), &context.actor, event, revision, now)?;
                operation = data;
            }
        } else if action == Action::Read
            && (request.expected.is_some()
                || request.account_revision.is_some()
                || request.reported_outcome != wire::EffectOutcome::Unspecified as i32)
        {
            return Err(Error::Invalid);
        }
        let result = api::OwnerRequestState {
            operation: Some(wire::Operation {
                operation_id: id.to_string(),
                target: Some(target_wire(target)),
                inventory_revision: number(&operation, "inventory_revision")?,
                plan_digest: stored_digest(&operation)?.to_vec(),
                state: operations::state(&operation)? as i32,
                outcome: number(&operation, "outcome")? as i32,
                provider_task_id: operation
                    .get("provider_task")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                revision: number(&operation, "revision")?,
            }),
            arguments,
            change: string(&operation, "action")?
                .strip_prefix("owner.")
                .ok_or(Error::Corrupt)?
                .to_owned(),
            approved: operation.get("approved") == Some(&Value::Bool(true)),
            owner_reported: operation.get("owner_reported") == Some(&Value::Bool(true)),
            arguments_complete,
            account_revision: number(&operation, "account_revision")?,
            expires_at_ms: number(&operation, "expires")?,
        };
        Ok(reply(api::reply::Result::OwnerRequest(result)))
    }
}

impl Tx<'_> {
    pub(in super::super) fn require_no_account_references(&self, target: AssetRef) -> Result<()> {
        self.require_no_account_request(target)?;
        let references = self.query(
            "MATCH (n:OmAccountLink {asset_id:$asset}) RETURN {} AS p LIMIT 1",
            params([("asset", text(asset_key(target)))]),
        )?;
        if !references.is_empty() {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub(in super::super) fn account_links(&self, account: AssetRef) -> Result<Vec<Properties>> {
        let links = self.find_by(&ACCOUNT_LINK, &ACCOUNT_ID, asset_key(account))?;
        if links.len() > MAX_LINKS {
            return Err(Error::Limit);
        }
        Ok(links)
    }

    /// Whether the account currently manages the resource.
    fn require_managed(&self, account: AssetRef, target: AssetRef) -> Result<()> {
        let link = self
            .find(
                &ACCOUNT_LINK,
                &link_id(account, LinkKind::ManagedResource, target),
            )?
            .ok_or(Error::Missing)?;
        if stored::resource(&link)? != target {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    /// Lets go of what a resource held as an account: its links, and the provider
    /// identity, which another account may describe from now on.
    pub(in super::super) fn retire_account(&mut self, account: AssetRef) -> Result<()> {
        for link in self.account_links(account)? {
            self.remove_against(&ACCOUNT_LINK, &string(&link, ACCOUNT_LINK.key)?, &link)?;
        }
        self.remove(&ACCOUNT, &asset_key(account))?;
        Ok(())
    }

    fn account_state(
        &self,
        context: &Context,
        account: AssetRef,
        cursor: Option<&str>,
    ) -> Result<api::ExternalAccountState> {
        let row = self.asset(account)?;
        let mut metadata = None;
        if let Some(data) = self.find(&ACCOUNT, &asset_key(account))? {
            let mut visible = api::AccountMetadata::default();
            if permitted(context, account, "issuer", false) {
                visible.issuer = string(&data, "issuer")?;
            }
            if permitted(context, account, "subject", false) {
                visible.subject = string(&data, "subject")?;
            }
            if permitted(context, account, "account_kind", false) {
                visible.kind = number(&data, "account_kind")? as i32;
            }
            if permitted(context, account, "delegation", false) {
                visible.delegation = number(&data, "delegation")? as i32;
            }
            for (name, value) in [
                ("login", &mut visible.login),
                ("sender", &mut visible.sender),
                ("credential_binding_id", &mut visible.credential_binding_id),
                ("recovery_route", &mut visible.recovery_route),
            ] {
                if permitted(context, account, name, false) {
                    *value = data.get(name).and_then(Value::as_str).map(str::to_owned);
                }
            }
            if visible.sender.is_some() {
                visible.sender_kind = typed_values::read_kind(&data, "sender_kind")?;
            }
            if visible.recovery_route.is_some() {
                visible.recovery_route_kind =
                    typed_values::read_kind(&data, "recovery_route_kind")?;
            }
            if METADATA_FIELDS
                .iter()
                .any(|field| permitted(context, account, field, false))
            {
                metadata = Some(visible);
            }
        }
        let mut links = Vec::new();
        let mut related = Vec::new();
        if permitted(context, account, "account.bindings", false) {
            let rows = self.account_links(account)?;
            let keys = rows
                .iter()
                .map(|row| row.get("asset_id").cloned().ok_or(Error::Corrupt))
                .collect::<Result<Vec<_>>>()?;
            let targets = self.query(
                "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN properties(n) AS p",
                params([("keys", Value::Array(keys))]),
            )?;
            let targets = targets
                .into_iter()
                .map(|row| stored::resource(&row).map(|t| (t, row)))
                .collect::<Result<BTreeMap<_, _>>>()?;
            for link in rows {
                let target = stored::resource(&link)?;
                let Some(row) = targets.get(&target) else {
                    continue;
                };
                if number(row, "adoption")? == wire::Adoption::Adopted as u64
                    && context.field(
                        target,
                        number(row, "kind")? as i32,
                        "account.bindings",
                        false,
                    )
                {
                    links.push(api::AccountLink {
                        kind: number(&link, LINK_KIND.name)? as i32,
                        target: Some(target_wire(target)),
                    });
                    let fields =
                        if context.field(target, number(row, "kind")? as i32, "name", false) {
                            row.get("name")
                                .and_then(Value::as_str)
                                .map(|name| wire::Field {
                                    name: "name".into(),
                                    value: Some(field::Value::Text(name.into())),
                                })
                                .into_iter()
                                .collect()
                        } else {
                            Vec::new()
                        };
                    related.push(api::Item {
                        target: Some(target_wire(target)),
                        kind: number(row, "kind")? as i32,
                        revision: number(row, "revision")?,
                        fields,
                    });
                }
            }
        }
        let revision = number(&self.root, "revision")?;
        let mut requests = Vec::new();
        let mut next = None;
        if permitted(context, account, "account.requests", false) {
            let mut after = String::new();
            let fingerprint = assets::query_fingerprint(
                &api::Query {
                    roots: vec![target_wire(account)],
                    ..Default::default()
                },
                context,
            );
            if let Some(cursor) = cursor {
                if cursor.len() > 256 {
                    return Err(Error::Invalid);
                }
                let parts: Vec<_> = cursor.split(':').collect();
                if parts.len() != 4
                    || parts[0].parse::<u64>().ok() != Some(revision)
                    || parts[1] != fingerprint
                    || parts[2].parse::<u64>().ok() != Some(context.authority_revision)
                {
                    return Err(Error::Expired);
                }
                after = parts[3].into();
            }
            let mut values = HashMap::from([
                ("account".into(), text(asset_key(account))),
                ("incarnation".into(), text(account.incarnation.to_string())),
                ("after".into(), text(&after)),
            ]);
            let visible =
                assets::visible_clause_for(context, Some("account.requests"), &mut values, "a");
            let rows = self.query(&format!("MATCH (n:OmOperation {{request_account_id:$account}}) MATCH (a:OmAsset {{asset_id:n.asset_id}}) WHERE n.request_account_incarnation=$incarnation AND a.incarnation=n.incarnation AND a.adoption={} AND n.operation_id>$after AND {visible} RETURN properties(n) AS p ORDER BY n.operation_id LIMIT 21", wire::Adoption::Adopted as i32), Some(values))?;
            for operation in rows {
                let id = string(&operation, operations::OPERATION.key)?;
                if requests.len() == 20 {
                    next = Some(format!(
                        "{revision}:{fingerprint}:{}:{after}",
                        context.authority_revision
                    ));
                    break;
                }
                after.clone_from(&id);
                let target = stored::resource(&operation)?;
                requests.push(wire::Operation {
                    operation_id: id,
                    target: Some(target_wire(target)),
                    inventory_revision: number(&operation, "inventory_revision")?,
                    plan_digest: stored_digest(&operation)?.to_vec(),
                    state: number(&operation, "state")? as i32,
                    outcome: number(&operation, "outcome")? as i32,
                    provider_task_id: None,
                    revision: number(&operation, "revision")?,
                });
            }
        } else if cursor.is_some() {
            return Err(Error::Denied);
        }
        let writable = METADATA_FIELDS
            .into_iter()
            .chain(["account.bindings"])
            .filter(|field| permitted(context, account, field, true))
            .map(str::to_owned)
            .collect();
        Ok(api::ExternalAccountState {
            item: Some(api::Item {
                target: Some(target_wire(account)),
                kind: wire::AssetKind::ProviderAccount as i32,
                revision: number(&row, "revision")?,
                fields: Vec::new(),
            }),
            metadata,
            links,
            related,
            requests,
            requests_next: next,
            authorized: CAPABILITIES
                .into_iter()
                .filter(|(_, field)| permitted(context, account, field, true))
                .map(|(cap, _)| cap as i32)
                .collect(),
            writable,
            metadata_fully_readable: METADATA_FIELDS
                .into_iter()
                .all(|field| permitted(context, account, field, false)),
            revision,
        })
    }
}
