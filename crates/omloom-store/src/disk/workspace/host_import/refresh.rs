use super::{evidence::Layer, *};

impl Tx<'_> {
    pub(super) fn refresh_source(
        &self,
        context: &Context,
        request: &api::HostImport,
        working: &api::WorkingContext,
    ) -> Result<(String, String)> {
        let refresh = request.refresh.as_ref().ok_or(Error::Invalid)?;
        mappings::source_ref(&refresh.source_ref)?;
        let host = parse_target(refresh.host.as_ref())?;
        let row = self.visible_asset(context, host)?;
        if !matches!(
            wire::AssetKind::try_from(number(&row, "kind")? as i32),
            Ok(wire::AssetKind::Device | wire::AssetKind::VirtualMachine)
        ) {
            return Err(Error::Invalid);
        }
        self.selection(context, working, false)?
            .contains(host, self)?;
        let kind = number(&row, "kind")? as i32;
        if !context.field(host, kind, "identity_evidence", false) {
            return Err(Error::Denied);
        }
        let report = request.report.as_deref().ok_or(Error::Invalid)?;
        let source = self
            .find(&HOST_MAPPING, &refresh.source_ref)?
            .ok_or(Error::Missing)?;
        let name = string(&source, "source")?;
        // The source stays its importer's, whoever is permitted to refresh it.
        let importer = mappings::importer(&source)
            .ok_or(Error::Conflict)?
            .to_owned();
        if stored::resource(&source)? != host
            || refresh.source_ref
                != if report.source_basis.is_empty() {
                    manual_mapping(&importer, &name, host)
                } else {
                    mapping(&importer, &name, &report.source_basis, "hardware")
                }
            || (!request.source.is_empty() && request.source != name)
        {
            return Err(Error::Conflict);
        }
        Ok((name, importer))
    }

    pub(super) fn host_parent(
        &self,
        context: &Context,
        request: &api::HostImport,
        name: &str,
        importer: &str,
        resolved: &BTreeMap<&str, AssetRef>,
    ) -> Result<AssetRef> {
        if let Some(target) = resolved.get(name) {
            return Ok(*target);
        }
        if request.refresh.is_none() {
            return Err(Error::Invalid);
        }
        let report = request.report.as_deref().ok_or(Error::Invalid)?;
        if report.source_basis.is_empty() {
            // Omitted anonymous parents cannot inherit a previous package's
            // association merely from a local candidate key.
            return Err(Error::Invalid);
        }
        let row = self
            .find(
                &HOST_MAPPING,
                &mapping(importer, &request.source, &report.source_basis, name),
            )?
            .ok_or(Error::Conflict)?;
        let target = stored::resource(&row)?;
        self.visible_asset(context, target)?;
        Ok(target)
    }

    pub(super) fn refresh_fields(
        &mut self,
        context: &Context,
        target: AssetRef,
        old: Option<&Properties>,
        node: &api::HostFinding,
        report: &api::HostReport,
    ) -> Result<(Option<String>, Vec<wire::Field>)> {
        let row = self.visible_asset(context, target)?;
        let kind = number(&row, "kind")? as i32;
        let mut source = old
            .and_then(|old| old.get(mappings::EVIDENCE_SOURCE.name))
            .and_then(Value::as_str)
            .map(str::to_owned);
        self.require_changes(context, target, kind, &node.fields)?;
        for field in &node.fields {
            if !context.field(target, kind, &field.name, false) {
                return Err(Error::Denied);
            }
        }
        // Replaying the original adoption package does not manufacture a second
        // observation of the same collection. New windows retain current claims.
        if let Some(old) = old
            && source.is_none()
            && number(old, "observed_at")? == report.observed_at
        {
            return Ok((None, Vec::new()));
        }
        let source = source.get_or_insert_with(|| SourceId::generate().to_string());
        let known = self.evidence(target.asset)?;
        let observation = wire::Observation {
            evidence: Some(wire::Evidence {
                source_id: source.clone(),
                source_revision: Some(report.boot_basis.clone()),
                observed_at_ms: report.observed_at,
                // A file proves its collection instant, not a future health lease.
                valid_until_ms: report.observed_at,
                fields: node.fields.clone(),
            }),
            scan_id: None,
        };
        let mut previous = Vec::new();
        for field in &node.fields {
            let id = evidence::claim_id(target.asset, Layer::Observed, source, &field.name);
            if let Some(claim) = known.get(&id) {
                previous.push(claim.value()?);
            }
        }
        let update = wire::Asset {
            observed: vec![observation],
            ..Default::default()
        };
        known.admit(&update)?;
        self.record_observations(
            target.asset,
            kind,
            Layer::Observed,
            &update.observed,
            false,
            &known,
        )?;
        Ok((Some(source.clone()), previous))
    }
}

impl Store {
    pub(in crate::disk::workspace) fn workspace_host_sources(
        &self,
        context: &Context,
        request: api::HostSources,
        working: &api::WorkingContext,
    ) -> Result<api::Reply> {
        let host = parse_target(request.host.as_ref())?;
        let tx = self.begin()?;
        let host_row = tx.visible_asset(context, host)?;
        let kind = number(&host_row, "kind")? as i32;
        if !matches!(
            wire::AssetKind::try_from(kind),
            Ok(wire::AssetKind::Device | wire::AssetKind::VirtualMachine)
        ) {
            return Err(Error::Invalid);
        }
        if !context.field(host, kind, "identity_evidence", false) {
            return Err(Error::Denied);
        }
        tx.selection(context, working, false)?.contains(host, &tx)?;
        if let Some(probe) = request.probe {
            mappings::source_ref(&probe.source_ref)?;
            if request.report.is_some() || probe.targets.is_empty() || probe.targets.len() > 25 {
                return Err(Error::Invalid);
            }
            let root = tx
                .find(&HOST_MAPPING, &probe.source_ref)?
                .ok_or(Error::Missing)?;
            let name = string(&root, "source")?;
            let importer = mappings::importer(&root).ok_or(Error::Denied)?;
            if stored::resource(&root)? != host
                || probe.source_ref != manual_mapping(importer, &name, host)
            {
                return Err(Error::Denied);
            }
            let targets = probe
                .targets
                .iter()
                .map(|v| parse_target(Some(v)))
                .collect::<Result<BTreeSet<_>>>()?;
            let assets = tx.resources_by_id(targets.iter().copied())?;
            let rows = tx.host_mappings_by_id(
                targets
                    .iter()
                    .map(|target| manual_mapping(importer, &name, *target)),
            )?;
            let within = tx.owned_focuses(
                context,
                &[target_wire(host)],
                &targets.iter().copied().collect::<Vec<_>>(),
            )?;
            let mut matchable = Vec::new();
            for candidate in targets {
                let Some(asset) = assets.get(&candidate.asset) else {
                    continue;
                };
                match tx.require_visible_asset(context, candidate, asset) {
                    Ok(()) => {}
                    Err(Error::Denied | Error::Missing) => continue,
                    Err(e) => return Err(e),
                }
                if !within.contains(&candidate) {
                    continue;
                }
                if !context.field(
                    candidate,
                    number(asset, "kind")? as i32,
                    "identity_evidence",
                    false,
                ) {
                    continue;
                }
                if let Some(row) = rows.get(&manual_mapping(importer, &name, candidate))
                    && stored::resource(row)? == candidate
                {
                    matchable.push(target_wire(candidate));
                }
            }
            return Ok(reply(api::reply::Result::HostSourceOptions(
                api::HostSourceOptions {
                    sources: vec![api::HostSource {
                        reference: probe.source_ref,
                        label: name,
                        matchable_targets: matchable,
                        ..Default::default()
                    }],
                },
            )));
        }
        let report = request.report.as_deref().ok_or(Error::Invalid)?;
        validate_parts(report, true)?;
        let scope = api::WorkingContext {
            roots: vec![target_wire(host)],
            ..Default::default()
        };
        let mut sources = Vec::new();
        // HostSourceOptions is Reply field 27, with a two-byte tag. Reserve the
        // largest length prefix before admitting independently bounded sources.
        let mut reply_bytes = 2 + prost::length_delimiter_len(MAX_REPLY_BYTES);
        for row in tx.host_mappings(host, MAX_IMPORT)? {
            let Some(importer) = mappings::importer(&row) else {
                continue;
            };
            let reference = string(&row, "mapping_id")?;
            let name = string(&row, "source")?;
            let expected = if report.source_basis.is_empty() {
                manual_mapping(importer, &name, host)
            } else {
                mapping(importer, &name, &report.source_basis, "hardware")
            };
            if reference != expected {
                continue;
            }
            if report.source_basis.is_empty() {
                if !report
                    .findings
                    .iter()
                    .any(|finding| finding.key == "hardware")
                {
                    continue;
                }
                sources.push(api::HostSource {
                    reference,
                    label: name,
                    // The card supplies the explicitly selected host only.
                    // Installation/component continuity still needs confirmation.
                    matches: vec![api::HostSelection {
                        key: "hardware".into(),
                        target: Some(target_wire(host)),
                        kind: None,
                    }],
                    ..Default::default()
                });
                continue;
            }
            let mut matches = Vec::new();
            let mapped = tx.host_mappings_by_id(
                report
                    .findings
                    .iter()
                    .map(|node| mapping(importer, &name, &report.source_basis, &node.key)),
            )?;
            let targets = mapped
                .values()
                .map(stored::resource)
                .collect::<Result<Vec<_>>>()?;
            let assets = tx.resources_by_id(targets.iter().copied())?;
            let within_host = tx.owned_focuses(context, &scope.roots, &targets)?;
            for node in &report.findings {
                let Some(mapped) =
                    mapped.get(&mapping(importer, &name, &report.source_basis, &node.key))
                else {
                    continue;
                };
                let target = stored::resource(mapped)?;
                let Some(asset) = assets.get(&target.asset) else {
                    continue;
                };
                match tx.require_visible_asset(context, target, asset) {
                    Ok(()) => {}
                    Err(Error::Denied | Error::Missing) => continue,
                    Err(error) => return Err(error),
                }
                if !within_host.contains(&target) {
                    continue;
                }
                if node.kind != wire::AssetKind::Unspecified as i32
                    && number(asset, "kind")? as i32 != node.kind
                {
                    continue;
                }
                let actual = number(asset, "kind")? as i32;
                if !node.identity.is_empty()
                    && !context.field(target, actual, "identity_evidence", true)
                {
                    continue;
                }
                if actual == wire::AssetKind::Interface as i32
                    && !context.field(target, actual, "current_addresses", true)
                {
                    continue;
                }
                if node.fields.iter().any(|field| {
                    !context.field(target, actual, &field.name, false)
                        || !context.field(target, actual, &field.name, true)
                }) {
                    continue;
                }
                matches.push(api::HostSelection {
                    key: node.key.clone(),
                    target: Some(target_wire(target)),
                    kind: None,
                });
            }
            if matches.is_empty() {
                continue;
            }
            let source = api::HostSource {
                reference,
                label: mappings::label(&row)?.into(),
                matches,
                ..Default::default()
            };
            let size = source.encoded_len();
            reply_bytes += 1 + prost::length_delimiter_len(size) + size;
            if reply_bytes > MAX_REPLY_BYTES {
                return Err(Error::Limit);
            }
            sources.push(source);
        }
        Ok(reply(api::reply::Result::HostSourceOptions(
            api::HostSourceOptions { sources },
        )))
    }
}
