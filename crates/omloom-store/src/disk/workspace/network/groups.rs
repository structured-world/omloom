use super::*;

pub(in crate::disk) fn reference(value: &str) -> Result<AssetRef> {
    let (asset, incarnation) = value.split_once('/').ok_or(Error::Corrupt)?;
    Ok(AssetRef {
        asset: asset.parse().map_err(|_| Error::Corrupt)?,
        incarnation: incarnation.parse().map_err(|_| Error::Corrupt)?,
    })
}
pub(super) fn mechanism(row: &Properties) -> Result<api::SharedUse> {
    api::SharedUse::from_str_name(&string(row, "sharing")?).ok_or(Error::Corrupt)
}
/// RFC 9568 section 5.2.3: a virtual router is identified within its link and
/// address family.
fn virtual_router(link: AssetRef, family: u64, vrid: u32) -> String {
    format!("{}/{family}/{vrid}", identity(link))
}
fn settings(
    sharing: api::SharedUse,
    family: u64,
    router: Option<(AssetRef, u32)>,
) -> Result<Properties> {
    let mut facts = props([
        ("sharing", text(sharing.as_str_name())),
        ("family", int(family)?),
    ]);
    if let Some((link, vrid)) = router {
        facts.extend(props([
            ("link_scope", text(identity(link))),
            ("vrid", int(u64::from(vrid))?),
            ("allocation", text(virtual_router(link, family, vrid))),
        ]));
    }
    Ok(facts)
}

impl Store {
    pub(in super::super) fn workspace_group_settings(
        &self,
        context: &Context,
        request: api::Network,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        if request.clear_name
            || !request.cidr.is_empty()
            || request.address_space.is_some()
            || request.routing.is_some()
            || request.vlan_id.is_some()
            || request.group.is_some()
            || !request.group_name.is_empty()
            || request.expected_group.is_some()
            || request.previous_group_revision.is_some()
            || request.next_available
        {
            return Err(Error::Invalid);
        }
        let target = parse_target(request.target.as_ref())?;
        let mut tx = self.begin()?;
        tx.check_network_context(context, working, &request)?;
        let old = tx.workspace_group_member_owner(context, target, request.expected)?;
        let sharing = api::SharedUse::try_from(request.sharing).map_err(|_| Error::Invalid)?;
        if !matches!(sharing, api::SharedUse::Vrrp | api::SharedUse::Anycast) {
            return Err(Error::Invalid);
        }
        let changed_context = old.get("sharing") != Some(&text(sharing.as_str_name()))
            || old.get("link_scope")
                != request
                    .link
                    .as_ref()
                    .map(|t| parse_target(Some(t)).map(|t| text(identity(t))))
                    .transpose()?
                    .as_ref();
        if changed_context
            && (tx.is_in_address_plan(wire::AssetKind::AddressGroup as i32, target)?
                || !tx.participants(target)?.is_empty())
        {
            return Err(Error::Conflict);
        }
        let family = number(&old, "family")?;
        let router = if sharing == api::SharedUse::Vrrp {
            let link = parse_target(request.link.as_ref())?;
            if number(&tx.visible_asset(context, link)?, "kind")?
                != wire::AssetKind::L2Domain as u64
            {
                return Err(Error::Invalid);
            }
            let Some(vrid @ 1..=255) = request.vrid else {
                return Err(Error::field("vrid", VRID_RANGE));
            };
            if tx
                .allocated(
                    wire::AssetKind::AddressGroup,
                    &virtual_router(link, family, vrid),
                )?
                .is_some_and(|owner| owner != target)
            {
                return Err(Error::Conflict);
            }
            Some((link, vrid))
        } else {
            if request.link.is_some() || request.vrid.is_some() {
                return Err(Error::Invalid);
            }
            None
        };
        tx.workspace_network_write(
            context,
            api::Write {
                target: Some(target_wire(target)),
                expected: request.expected,
                kind: wire::AssetKind::AddressGroup as i32,
                changes: vec![wire::Field {
                    name: "name".into(),
                    value: Some(field::Value::Text(request.name)),
                }],
                parent: None,
            },
            now,
        )?;
        tx.save_network_facts(
            target,
            settings(sharing, family, router)?,
            &context.actor,
            "group.settings",
            now,
        )?;
        Ok(mutation(tx.commit()?, vec![target_wire(target)]))
    }
}

impl Tx<'_> {
    pub(in super::super) fn workspace_shared_group(
        &mut self,
        context: &Context,
        request: &mut api::Network,
        family: u64,
        now: u64,
    ) -> Result<Option<AssetRef>> {
        if let Some(selected) = request.group.as_ref() {
            if !request.group_name.is_empty()
                || request.sharing != api::SharedUse::Unspecified as i32
            {
                return Err(Error::Invalid);
            }
            let target = parse_target(Some(selected))?;
            let root = self.visible_asset(context, target)?;
            if number(&root, "kind")? != wire::AssetKind::AddressGroup as u64 {
                return Err(Error::Invalid);
            }
            if request.expected_group != Some(number(&root, "revision")?) {
                return Err(Error::Conflict);
            }
            if !context.field(
                target,
                wire::AssetKind::AddressGroup as i32,
                "network",
                true,
            ) {
                return Err(Error::Denied);
            }
            let sharing = mechanism(&root)?;
            if sharing == api::SharedUse::Vrrp {
                if request.vrid.is_some() || number(&root, "family")? != family {
                    return Err(Error::Invalid);
                }
                let link = reference(&string(&root, "link_scope")?)?;
                // A link-local allocation parent already supplies this same L2 boundary.
                if let Some(provided) = request.link.as_ref()
                    && parse_target(Some(provided))? != link
                {
                    return Err(Error::Invalid);
                }
                request.link = Some(target_wire(link));
            } else if request.vrid.is_some() {
                return Err(Error::Invalid);
            }
            request.sharing = sharing as i32;
            return Ok(Some(target));
        }
        if request.expected_group.is_some() {
            return Err(Error::Invalid);
        }
        let sharing = api::SharedUse::try_from(request.sharing).map_err(|_| Error::Invalid)?;
        if sharing == api::SharedUse::Exclusive {
            if !request.group_name.is_empty() || request.vrid.is_some() {
                return Err(Error::Invalid);
            }
            return Ok(None);
        }
        if !matches!(sharing, api::SharedUse::Vrrp | api::SharedUse::Anycast) {
            return Err(Error::Invalid);
        }
        if request.group_name.trim().is_empty() {
            return Err(Error::field("group_name", FieldReason::Required));
        }
        if request.group_name.len() > 160 {
            return Err(Error::field(
                "group_name",
                FieldReason::TooLong { bytes: 160 },
            ));
        }
        let router = if sharing == api::SharedUse::Vrrp {
            let link = parse_target(request.link.as_ref())?;
            let Some(vrid @ 1..=255) = request.vrid else {
                return Err(Error::field("vrid", VRID_RANGE));
            };
            if number(&self.visible_asset(context, link)?, "kind")?
                != wire::AssetKind::L2Domain as u64
            {
                return Err(Error::Invalid);
            }
            Some((link, vrid))
        } else {
            if request.vrid.is_some() {
                return Err(Error::Invalid);
            }
            None
        };
        if let Some((link, vrid)) = router
            && self
                .allocated(
                    wire::AssetKind::AddressGroup,
                    &virtual_router(link, family, vrid),
                )?
                .is_some()
        {
            return Err(Error::Conflict);
        }
        let target = self.workspace_network_write(
            context,
            api::Write {
                kind: wire::AssetKind::AddressGroup as i32,
                changes: vec![wire::Field {
                    name: "name".into(),
                    value: Some(field::Value::Text(request.group_name.trim().into())),
                }],
                ..Default::default()
            },
            now,
        )?;
        if !context.field(
            target,
            wire::AssetKind::AddressGroup as i32,
            "network",
            true,
        ) {
            return Err(Error::Denied);
        }
        self.add_network_facts(target, settings(sharing, family, router)?)?;
        Ok(Some(target))
    }

    pub(in super::super) fn workspace_group_member_owner(
        &self,
        context: &Context,
        group: AssetRef,
        expected: Option<u64>,
    ) -> Result<Properties> {
        let root = self.visible_asset(context, group)?;
        if number(&root, "kind")? != wire::AssetKind::AddressGroup as u64 {
            return Err(Error::Invalid);
        }
        if expected != Some(number(&root, "revision")?) {
            return Err(Error::Conflict);
        }
        if !context.field(group, wire::AssetKind::AddressGroup as i32, "network", true) {
            return Err(Error::Denied);
        }
        Ok(root)
    }
}
