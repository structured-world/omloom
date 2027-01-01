//! Source identity is a qualified binding, independent of its display label.
//! Relocation preserves individual observation windows and current-only state.
use super::{
    current_facts::{
        ADDRESS, ADDRESS_SOURCE, FACT_FRESHNESS, NETWORK_COVERAGE, NETWORK_SOURCE, POLICY, ROUTE,
        RULE, SOCKET, fact_id,
    },
    table::Table,
    *,
};
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Addresses,
    Network,
}
impl Family {
    fn name(self) -> &'static str {
        match self {
            Self::Addresses => "address-sources",
            Self::Network => "network-sources",
        }
    }
    pub fn sources(self) -> &'static Table {
        match self {
            Self::Addresses => &ADDRESS_SOURCE,
            Self::Network => &NETWORK_SOURCE,
        }
    }
    /// The records its sources keep, in the order of the sections of a report.
    pub fn facts(self) -> &'static [&'static Table] {
        static ADDRESSES: [&Table; 1] = [&ADDRESS];
        static NETWORK: [&Table; 4] = [&SOCKET, &ROUTE, &RULE, &POLICY];
        match self {
            Self::Addresses => &ADDRESSES,
            Self::Network => &NETWORK,
        }
    }
    /// Facts one resource may keep across all sources of this family.
    pub fn limit(self) -> usize {
        match self {
            Self::Addresses => 64,
            Self::Network => current_facts::MAX_FACTS,
        }
    }
    /// The right that covers reading and changing them.
    pub fn field(self) -> &'static str {
        match self {
            Self::Addresses => "current_addresses",
            Self::Network => network_facts::FIELD,
        }
    }
    pub fn key(self, target: AssetRef, name: &str, binding: Option<&str>) -> String {
        match binding {
            Some(binding) => current_facts::source_key(&format!("native/{}", self.name()), binding),
            None => current_facts::source_key(
                &format!("{}/{}/{}", target.asset, target.incarnation, self.name()),
                name,
            ),
        }
    }
}
pub(super) struct Relocation<'a> {
    pub from: AssetRef,
    pub to: AssetRef,
    pub old: &'a str,
    pub new: &'a str,
    pub name: &'a str,
    pub binding: Option<&'a str>,
    pub family: Family,
}

impl Tx<'_> {
    /// Names the source of a native object. One entered by hand under the same
    /// label becomes this source only when the object's mapping and collection
    /// window prove it; otherwise its dated facts stay, marked as unresolved.
    pub(super) fn native_source(
        &mut self,
        target: AssetRef,
        name: &str,
        binding: &str,
        base_binding: &str,
        family: Family,
    ) -> Result<String> {
        let key = family.key(target, name, Some(binding));
        if let Some(current) = self.find(family.sources(), &key)? {
            if stored::resource(&current)? != target
                || current.get("binding") != Some(&text(binding))
            {
                return Err(Error::Conflict);
            }
            return Ok(key);
        }
        let unqualified = family.key(target, name, None);
        let Some(old) = self.find(family.sources(), &unqualified)? else {
            return Ok(key);
        };
        let suffix = if family == Family::Network {
            Some(
                binding
                    .strip_prefix(&format!("{base_binding}/"))
                    .ok_or(Error::Invalid)?,
            )
        } else {
            None
        };
        let mappings = self
            .fact_rows(&format!("{}/host-mappings", asset_key(target)), 128)?
            .into_iter()
            .filter(|p| {
                p.get("namespace")
                    .or_else(|| p.get("source"))
                    .and_then(Value::as_str)
                    .is_some_and(|label| match suffix {
                        Some(suffix) => name == format!("{label} / {suffix}"),
                        None => name == label,
                    })
            })
            .collect::<Vec<_>>();
        if mappings.len() == 1
            && string(&mappings[0], "key")? == base_binding
            && number(&mappings[0], "observed")? == number(&old, "observed_at")?
        {
            self.relocate_source(
                None,
                Relocation {
                    from: target,
                    to: target,
                    old: &unqualified,
                    new: &key,
                    name,
                    binding: Some(binding),
                    family,
                },
            )?;
        } else if !mappings.is_empty() {
            self.amend(
                family.sources(),
                &unqualified,
                &old,
                props([("unresolved", Value::Bool(true))]),
            )?;
        }
        Ok(key)
    }
    pub(super) fn relocate_source(
        &mut self,
        context: Option<&Context>,
        move_: Relocation<'_>,
    ) -> Result<()> {
        let Relocation {
            from,
            to,
            old,
            new,
            name,
            binding,
            family,
        } = move_;
        let mut source = self.find(family.sources(), old)?.ok_or(Error::Missing)?;
        if stored::resource(&source)? != from {
            return Err(Error::Conflict);
        }
        if old != new && self.find(family.sources(), new)?.is_some() {
            return Err(Error::Conflict);
        }
        if context.is_none() && (from != to || name != string(&source, "source")?) {
            return Err(Error::Invalid);
        }
        let observed = number(&source, "observed_at")?;
        let mut input = api::HostNetwork::default();
        if family == Family::Network {
            let body = self.find(&NETWORK_COVERAGE, old)?.ok_or(Error::Corrupt)?;
            input =
                api::HostNetwork::decode(binary(&body, "payload")?).map_err(|_| Error::Corrupt)?;
            input.installation = Some(target_wire(to));
            input.source = name.into();
            input.observed_at = observed;
            let mut coverage = network_facts::coverage(&input);
            coverage.observed_at = 0;
            self.save(
                &NETWORK_COVERAGE,
                new,
                props([("payload", Value::Binary(coverage.encode_to_vec()))]),
            )?;
            if old != new {
                self.remove_against(&NETWORK_COVERAGE, old, &body)?;
            }
        }
        let mut addresses = Vec::new();
        for (index, &table) in family.facts().iter().enumerate() {
            let rows = self.current_facts(table, old, family.limit())?;
            let windows = self.fact_windows(&rows)?;
            for before in rows {
                let id = string(&before, "fact_id")?;
                let window = windows.get(&id).ok_or(Error::Corrupt)?;
                let latest = window.get("observed_at") == Some(&int(observed)?);
                let mut row = before.clone();
                let identity = if family == Family::Addresses {
                    row.extend(stored::resource_props(to));
                    let value = api::CurrentAddress::decode(binary(&row, "payload")?)
                        .map_err(|_| Error::Corrupt)?;
                    let id = value.address.clone();
                    if latest {
                        addresses.push(value);
                    }
                    id
                } else {
                    let mut one = api::HostNetwork {
                        installation: Some(target_wire(to)),
                        ..Default::default()
                    };
                    match index {
                        0 => {
                            let value = api::SocketBind::decode(binary(&row, "payload")?)
                                .map_err(|_| Error::Corrupt)?;
                            if let Some(context) = context {
                                let service = parse_target(value.service.as_ref())?;
                                for write in [false, true] {
                                    if !context.field(
                                        service,
                                        wire::AssetKind::Service as i32,
                                        family.field(),
                                        write,
                                    ) {
                                        return Err(Error::Denied);
                                    }
                                }
                            }
                            one.sockets.push(value.clone());
                            if latest {
                                input.sockets.push(value);
                            }
                            row.extend(stored::resource_props(to));
                        }
                        1 => {
                            let value = api::LocalRoute::decode(binary(&row, "payload")?)
                                .map_err(|_| Error::Corrupt)?;
                            one.routes.push(value.clone());
                            if latest {
                                input.routes.push(value);
                            }
                        }
                        2 => {
                            let value = api::ApplicationRule::decode(binary(&row, "payload")?)
                                .map_err(|_| Error::Corrupt)?;
                            one.rules.push(value.clone());
                            if latest {
                                input.rules.push(value);
                            }
                        }
                        3 => {
                            let value = api::FirewallSetting::decode(binary(&row, "payload")?)
                                .map_err(|_| Error::Corrupt)?;
                            match api::firewall_setting::Kind::try_from(value.kind) {
                                Ok(api::firewall_setting::Kind::Enabled) => {
                                    one.firewall_enabled = Some(value.enabled);
                                    if latest {
                                        input.firewall_enabled = Some(value.enabled);
                                    }
                                }
                                Ok(api::firewall_setting::Kind::BlockAll) => {
                                    one.block_all = Some(value.enabled);
                                    if latest {
                                        input.block_all = Some(value.enabled);
                                    }
                                }
                                Ok(api::firewall_setting::Kind::AllowBuiltinSigned) => {
                                    one.allow_builtin_signed = Some(value.enabled);
                                    if latest {
                                        input.allow_builtin_signed = Some(value.enabled);
                                    }
                                }
                                Ok(api::firewall_setting::Kind::AllowDownloadedSigned) => {
                                    one.allow_downloaded_signed = Some(value.enabled);
                                    if latest {
                                        input.allow_downloaded_signed = Some(value.enabled);
                                    }
                                }
                                _ => return Err(Error::Corrupt),
                            }
                        }
                        _ => return Err(Error::Corrupt),
                    }
                    network_facts::sections(&one)?[index]
                        .keys()
                        .next()
                        .cloned()
                        .ok_or(Error::Corrupt)?
                };
                row.insert("source_id".into(), text(new));
                let next = fact_id(table, new, &identity);
                if next == id {
                    self.save_against(table, &id, row, Some(&before))?;
                    continue;
                }
                self.save(table, &next, row)?;
                self.save(&FACT_FRESHNESS, &next, window.clone())?;
                self.remove_against(&FACT_FRESHNESS, &id, window)?;
                self.remove_against(table, &id, &before)?;
            }
        }
        let before = source.clone();
        source.extend(stored::resource_props(to));
        source.insert("source".into(), text(name));
        if let Some(binding) = binding {
            source.insert("binding".into(), text(binding));
        }
        let digest = if family == Family::Addresses {
            addresses.sort_by(|a, b| a.address.cmp(&b.address));
            Sha256::digest(
                api::InterfaceAddresses {
                    interface: Some(target_wire(to)),
                    source: name.into(),
                    observed_at: observed,
                    addresses,
                    complete: flag(&source, "complete")?,
                }
                .encode_to_vec(),
            )
            .to_vec()
        } else {
            network_facts::source_digest(
                &network_facts::coverage(&input),
                &network_facts::sections(&input)?,
            )?
        };
        source.insert("digest".into(), Value::Binary(digest));
        if old == new {
            self.save_against(family.sources(), new, source, Some(&before))?;
        } else {
            self.save(family.sources(), new, source)?;
            self.remove_against(family.sources(), old, &before)?;
        }
        Ok(())
    }
}
