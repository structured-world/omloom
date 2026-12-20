use super::*;

pub(super) const PROPERTY_CHANGE: &str = "change-properties";

pub(super) fn select_pair(
    tx: &Tx<'_>,
    context: &Context,
    working: &api::WorkingContext,
    account: Option<AssetRef>,
    target: Option<AssetRef>,
    writing: bool,
) -> Result<()> {
    let selection = tx.selection(context, working, writing)?;
    let anchor = account.or(target).ok_or(Error::Invalid)?;
    // A selected managed resource can introduce its explicitly bound account.
    // The pair is still checked independently for visibility, rights and binding.
    match selection.contains(anchor, tx) {
        Err(Error::Denied) if account.is_some() && target.is_some() => {
            selection.contains(target.ok_or(Error::Invalid)?, tx)
        }
        result => result,
    }
}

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
        let anchor = account.or(target).ok_or(Error::Invalid)?;
        // Preparation reads the current basis; creation echoes that revision.
        select_pair(&tx, context, working, account, target, false)?;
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
                let fingerprint = assets::query_fingerprint(
                    &api::Query {
                        roots: vec![target_wire(account), target_wire(target)],
                        ..Default::default()
                    },
                    context,
                );
                let prefix = format!(
                    "{}:{}:{}:",
                    result.revision, context.authority_revision, fingerprint
                );
                let offset = match request.preparation_cursor.as_deref() {
                    None => 0,
                    Some(cursor) if cursor.len() <= 256 => cursor
                        .strip_prefix(&prefix)
                        .and_then(|offset| offset.parse::<usize>().ok())
                        .filter(|offset| *offset > 0 && *offset <= MAX_DEFINITIONS)
                        .ok_or(Error::Expired)?,
                    Some(_) => return Err(Error::Invalid),
                };
                let (fields, more) = tx.request_fields(context, target, kind, offset)?;
                result.fields = fields;
                if more {
                    result.next = Some(format!("{prefix}{}", offset + result.fields.len()));
                }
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
            _ => {
                let fingerprint = assets::query_fingerprint(
                    &api::Query {
                        roots: vec![target_wire(anchor)],
                        ..Default::default()
                    },
                    context,
                );
                let direction = if account.is_some() {
                    "resources"
                } else {
                    "accounts"
                };
                let prefix = format!(
                    "{}:{}:{}:{direction}:",
                    result.revision, context.authority_revision, fingerprint
                );
                let after = match request.preparation_cursor.as_deref() {
                    None => "",
                    Some(cursor) if cursor.len() <= 256 => cursor
                        .strip_prefix(&prefix)
                        .filter(|key| {
                            key.strip_prefix("asset/").is_some_and(|id| {
                                id.parse::<omloom_contracts::ids::AssetId>().is_ok()
                            })
                        })
                        .ok_or(Error::Expired)?,
                    Some(_) => return Err(Error::Invalid),
                };
                let (choices, more) =
                    tx.request_binding_choices(context, account, target, after)?;
                if more {
                    let last = parse_target(choices.last().and_then(|item| item.target.as_ref()))?;
                    result.next = Some(format!("{prefix}{}", asset_key(last)));
                }
                result.choices = choices;
            }
        }
        let response = reply(api::reply::Result::OwnerRequestPreparation(result));
        if response.encoded_len() > MAX_REPLY_BYTES {
            return Err(Error::Limit);
        }
        tx.commit()?;
        Ok(response)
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
        after: &str,
    ) -> Result<(Vec<api::Item>, bool)> {
        let mut values = HashMap::from([
            ("kind".into(), int(LinkKind::ManagedResource as u64)?),
            ("adopted".into(), int(wire::Adoption::Adopted as u64)?),
            ("after".into(), text(after)),
        ]);
        let binding =
            assets::visible_clause_for(context, Some("account.bindings"), &mut values, "a");
        let readable =
            assets::visible_clause_for(context, Some("account.requests"), &mut values, "a");
        let writable = assets::writable_clause_for(context, "account.request", &mut values, "a");
        let query = if let Some(account) = account {
            values.insert("anchor".into(), text(asset_key(account)));
            format!(
                "MATCH (l:OmRow {{parent:$anchor}}) MATCH (a:OmRow {{key:'asset/'+l.asset}}) WHERE l.link_kind=$kind AND l.incarnation=a.incarnation AND a.adoption=$adopted AND a.key>$after AND {binding} AND {readable} AND {writable} RETURN properties(a) AS p ORDER BY a.key LIMIT 33"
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
                "MATCH (l:OmRow {{asset:$asset}}) MATCH (a:OmRow {{key:l.parent}}) MATCH (m:OmRow {{key:a.key+'/account'}}) WHERE l.link_kind=$kind AND l.incarnation=$incarnation AND a.kind=$account_kind AND a.adoption=$adopted AND m.delegation=$owner_only AND a.key>$after AND {binding} AND {readable} AND {writable} AND {delegation} RETURN properties(a) AS p ORDER BY a.key LIMIT 33"
            )
        };
        let rows = self.query(&query, Some(values))?;
        let more = rows.len() > MAX_FIELDS;
        let choices = rows
            .iter()
            .take(MAX_FIELDS)
            .map(|row| endpoint(context, row))
            .collect::<Result<Vec<_>>>()?;
        Ok((choices, more))
    }

    fn request_fields(
        &self,
        context: &Context,
        target: AssetRef,
        kind: i32,
        mut skip: usize,
    ) -> Result<(Vec<api::OwnerRequestField>, bool)> {
        let allowed = |name: &str| {
            context.field(target, kind, name, false) && context.field(target, kind, name, true)
        };
        let mut fields = Vec::new();
        // A page of 32 fields with at most 64 choices of 160 bytes and a
        // 2048-byte accepted value fits the transport frame with endpoint labels.
        if kind == wire::AssetKind::Domain as i32 && allowed("dns_name") {
            if skip > 0 {
                skip -= 1;
            } else {
                fields.push(api::OwnerRequestField {
                    key: "dns_name".into(),
                    label: "DNS name".into(),
                    r#type: api::FieldType::Text as i32,
                    ..Default::default()
                });
            }
        }
        let mut definitions = self.workspace_rows("definitions", MAX_DEFINITIONS)?;
        definitions.sort_by(|left, right| {
            left.get("key")
                .and_then(Value::as_str)
                .cmp(&right.get("key").and_then(Value::as_str))
        });
        for row in definitions {
            let key = row
                .get("key")
                .and_then(Value::as_str)
                .and_then(|key| key.strip_prefix("definition/"))
                .ok_or(Error::Corrupt)?;
            if !allowed(key) {
                continue;
            }
            let Some(Value::Array(kinds)) = row.get("kinds") else {
                return Err(Error::Corrupt);
            };
            if flag(&row, "retired")?
                || !kinds
                    .iter()
                    .any(|value| value.as_int() == Some(i64::from(kind)))
            {
                continue;
            }
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if fields.len() == MAX_FIELDS {
                return Ok((fields, true));
            }
            let definition = definitions::definition(&row)?;
            fields.push(api::OwnerRequestField {
                key: definition.id,
                label: definition.name,
                r#type: definition.r#type,
                choices: definition.choices,
                current: None,
            });
        }
        if skip != 0 {
            return Err(Error::Expired);
        }
        Ok((fields, false))
    }
}
