use super::*;

pub(super) const PROPERTY_CHANGE: &str = "change-properties";

fn endpoint(context: &Context, row: &Properties) -> Result<api::Item> {
    let target = super::super::super::target(row)?;
    let kind = number(row, "kind")? as i32;
    let fields = if context.field(target, kind, "name", false) {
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
    Ok(api::Item {
        target: Some(target_wire(target)),
        kind,
        revision: number(row, "revision")?,
        fields,
    })
}

fn account_allowed(context: &Context, account: AssetRef) -> bool {
    permitted(context, account, "account.request", true)
        && permitted(context, account, "account.requests", false)
        && permitted(context, account, "account.bindings", false)
        && permitted(context, account, "delegation", false)
}

fn target_allowed(context: &Context, target: AssetRef, kind: i32) -> bool {
    context.field(target, kind, "account.request", true)
        && context.field(target, kind, "account.requests", false)
        && context.field(target, kind, "account.bindings", false)
}

fn requestable_property(kind: i32, name: &str) -> bool {
    (kind == wire::AssetKind::Domain as i32 && name == "dns_name")
        || name.parse::<AuthorityId>().is_ok()
}

pub(super) fn validate_property_permissions(
    context: &Context,
    account: AssetRef,
    target: AssetRef,
    kind: i32,
    arguments: &[wire::Field],
) -> Result<()> {
    if !account_allowed(context, account) || !target_allowed(context, target, kind) {
        return Err(Error::Denied);
    }
    if arguments.is_empty() {
        return Err(Error::Invalid);
    }
    for argument in arguments {
        if !requestable_property(kind, &argument.name)
            || !context.field(target, kind, &argument.name, false)
        {
            return Err(Error::Denied);
        }
    }
    Ok(())
}

impl Store {
    pub(super) fn prepare_owner_request(
        &self,
        context: &Context,
        request: api::OwnerRequest,
        working: &api::WorkingContext,
    ) -> Result<api::Reply> {
        if request.account_revision.is_some()
            || request.target_revision.is_some()
            || request.operation_id.is_some()
            || request.expected.is_some()
            || request.reported_outcome != wire::EffectOutcome::Unspecified as i32
            || !request.change.is_empty()
            || !request.arguments.is_empty()
            || !request.retry_key.is_empty()
            || request.expires_at_ms != 0
        {
            return Err(Error::Invalid);
        }
        let account = request
            .account
            .as_ref()
            .map(|value| parse_target(Some(value)))
            .transpose()?;
        let target = request
            .target
            .as_ref()
            .map(|value| parse_target(Some(value)))
            .transpose()?;
        let tx = self.begin()?;
        let selection = tx.selection(context, working, false)?;
        let anchor = account.or(target).ok_or(Error::Invalid)?;
        // The selected binding may connect two different navigation scopes.
        if let Err(error) = selection.contains(anchor, &tx) {
            if !matches!(error, Error::Denied) || target.is_none() {
                return Err(error);
            }
            selection.contains(target.ok_or(Error::Invalid)?, &tx)?;
        }
        let mut result = api::OwnerRequestPreparation {
            revision: number(&tx.root, "revision")?,
            ..Default::default()
        };
        if let Some(account) = account {
            let row = tx.visible_asset(context, account)?;
            if number(&row, "kind")? != wire::AssetKind::ProviderAccount as u64
                || !account_allowed(context, account)
            {
                return Err(Error::Denied);
            }
            let metadata = tx.get(&account_key(account))?.ok_or(Error::Incomplete)?;
            if number(&metadata, "delegation")? != api::AccountDelegation::OwnerOnly as u64 {
                return Err(Error::Incomplete);
            }
            result.account = Some(endpoint(context, &row)?);
        }
        if let Some(target) = target {
            let row = tx.visible_asset(context, target)?;
            if !target_allowed(context, target, number(&row, "kind")? as i32) {
                return Err(Error::Denied);
            }
            result.target = Some(endpoint(context, &row)?);
        }
        match (account, target) {
            (Some(account), Some(target)) => {
                let kind = result.target.as_ref().ok_or(Error::Corrupt)?.kind;
                tx.require_request_binding(context, account, target, kind)?;
                result.fields = tx.request_fields(context, target, kind)?;
                let keys = result
                    .fields
                    .iter()
                    .map(|schema| text(format!("{}/intent/{}", asset_key(target), schema.key)))
                    .collect();
                let rows = tx.query(
                    "UNWIND $keys AS key MATCH (n:OmRow {key:key}) RETURN properties(n) AS p",
                    params([("keys", Value::Array(keys))]),
                )?;
                let mut current = BTreeMap::new();
                for row in rows {
                    let value = inventory::read_field(&row)?;
                    current.insert(value.name.clone(), value);
                }
                for schema in &mut result.fields {
                    schema.current = current.remove(&schema.key);
                }
            }
            _ => result.choices = tx.request_binding_choices(context, account, target)?,
        }
        tx.commit()?;
        Ok(reply(api::reply::Result::OwnerRequestPreparation(result)))
    }
}

impl Tx<'_> {
    fn require_request_binding(
        &self,
        context: &Context,
        account: AssetRef,
        target: AssetRef,
        kind: i32,
    ) -> Result<()> {
        if !account_allowed(context, account) || !target_allowed(context, target, kind) {
            return Err(Error::Denied);
        }
        let binding = self
            .get(&link_key(account, LinkKind::ManagedResource, target))?
            .ok_or(Error::Missing)?;
        if super::super::super::target(&binding)? != target {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    fn request_binding_choices(
        &self,
        context: &Context,
        account: Option<AssetRef>,
        target: Option<AssetRef>,
    ) -> Result<Vec<api::Item>> {
        let mut values = HashMap::from([
            ("kind".into(), int(LinkKind::ManagedResource as u64)?),
            ("adopted".into(), int(wire::Adoption::Adopted as u64)?),
        ]);
        let binding =
            assets::visible_clause_for(context, Some("account.bindings"), &mut values, "a");
        let readable =
            assets::visible_clause_for(context, Some("account.requests"), &mut values, "a");
        let writable = assets::writable_clause_for(context, "account.request", &mut values, "a");
        let query = if let Some(account) = account {
            values.insert("anchor".into(), text(asset_key(account)));
            format!(
                "MATCH (l:OmRow {{parent:$anchor}}) MATCH (a:OmRow {{key:'asset/'+l.asset}}) WHERE l.link_kind=$kind AND l.incarnation=a.incarnation AND a.adoption=$adopted AND {binding} AND {readable} AND {writable} RETURN properties(a) AS p LIMIT 33"
            )
        } else {
            let target = target.ok_or(Error::Invalid)?;
            values.insert("asset".into(), text(target.asset.to_string()));
            values.insert("incarnation".into(), text(target.incarnation.to_string()));
            values.insert(
                "account_kind".into(),
                int(wire::AssetKind::ProviderAccount as u64)?,
            );
            values.insert(
                "owner_only".into(),
                int(api::AccountDelegation::OwnerOnly as u64)?,
            );
            let delegation =
                assets::visible_clause_for(context, Some("delegation"), &mut values, "a");
            format!(
                "MATCH (l:OmRow {{asset:$asset}}) MATCH (a:OmRow {{key:l.parent}}) MATCH (m:OmRow {{key:a.key+'/account'}}) WHERE l.link_kind=$kind AND l.incarnation=$incarnation AND a.kind=$account_kind AND a.adoption=$adopted AND m.delegation=$owner_only AND {binding} AND {readable} AND {writable} AND {delegation} RETURN properties(a) AS p LIMIT 33"
            )
        };
        let rows = self.query(&query, Some(values))?;
        if rows.len() > MAX_FIELDS {
            return Err(Error::Limit);
        }
        rows.iter().map(|row| endpoint(context, row)).collect()
    }

    fn request_fields(
        &self,
        context: &Context,
        target: AssetRef,
        kind: i32,
    ) -> Result<Vec<api::OwnerRequestField>> {
        let allowed = |name: &str| {
            context.field(target, kind, name, false) && context.field(target, kind, name, true)
        };
        let mut fields = Vec::new();
        if kind == wire::AssetKind::Domain as i32 && allowed("dns_name") {
            fields.push(api::OwnerRequestField {
                key: "dns_name".into(),
                label: "DNS name".into(),
                r#type: api::FieldType::Text as i32,
                ..Default::default()
            });
        }
        for row in self.workspace_rows("definitions", MAX_DEFINITIONS)? {
            let key = row
                .get("key")
                .and_then(Value::as_str)
                .and_then(|key| key.strip_prefix("definition/"))
                .ok_or(Error::Corrupt)?;
            if !allowed(key) {
                continue;
            }
            let definition = definitions::definition(&row)?;
            if !definition.retired && definition.kinds.contains(&kind) {
                fields.push(api::OwnerRequestField {
                    key: definition.id,
                    label: definition.name,
                    r#type: definition.r#type,
                    choices: definition.choices,
                    current: None,
                });
            }
        }
        Ok(fields)
    }
}
