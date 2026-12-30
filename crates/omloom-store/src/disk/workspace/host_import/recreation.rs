use super::*;
use wire::{AssetKind as K, RelationKind as R};

const CANDIDATE_LAYER: &str = "container-recreation";
const CANDIDATE_PREFIX: &str = "preview/recreation/";
const MAX_SOURCE_CANDIDATES: usize = 32;

fn candidate_parent(source: &str) -> String {
    format!(
        "{CANDIDATE_PREFIX}{}",
        current_facts::digest(source.as_bytes())
    )
}

fn candidate_key(source: &str, instance: &str) -> String {
    format!(
        "{}/{}",
        candidate_parent(source),
        current_facts::digest(instance.as_bytes())
    )
}

pub(super) fn instance_mapping_owner(alias: &str, workload: AssetRef) -> String {
    format!("{alias}|{}", network::identity(workload))
}

fn candidate_ref(reference: &str) -> Result<()> {
    let suffix = reference
        .strip_prefix(CANDIDATE_PREFIX)
        .ok_or(Error::Invalid)?;
    let (source, instance) = suffix.split_once('/').ok_or(Error::Invalid)?;
    if [source, instance]
        .iter()
        .any(|value| value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

pub(super) fn docker_instance(container: &api::HostFinding, workload: &api::HostFinding) -> bool {
    if container.kind != K::Container as i32 || !docker_workload(workload) {
        return false;
    }
    let Some(runtime) = container.runtime.as_deref() else {
        return false;
    };
    let Some(id) = field_text(&container.fields, "runtime_object_id") else {
        return false;
    };
    workload.parent.as_deref() == Some(runtime)
        && container.parent.as_deref() == Some(workload.key.as_str())
        && container.key == format!("{runtime}/container/{id}")
        && workload.key == format!("{runtime}/workload/{id}")
        && field_text(&container.fields, "runtime_lifetime").is_some()
}

struct FindingPair<'a> {
    workload: &'a api::HostFinding,
    instance: &'a api::HostFinding,
    runtime: AssetRef,
}

struct CandidateEvidence {
    report: api::HostReport,
    runtime: AssetRef,
    source: String,
    importer: String,
    dismiss_allowed: bool,
}

type WorkloadFields = Vec<(AssetRef, Vec<wire::Field>)>;
// None means the bounded association lookup could not establish a result.
type WorkloadLookup = Option<WorkloadFields>;
enum AssociationScope<'a> {
    Branch(&'a [wire::AssetRef]),
    Workloads(&'a [wire::AssetRef]),
}

fn matching_workloads(
    context: &Context,
    workloads: &WorkloadFields,
    node: &api::HostFinding,
    compose_only: bool,
) -> Result<Vec<AssetRef>> {
    let compose = compose_context(&node.fields);
    let standalone = wire::WorkloadKind::Standalone.as_str_name();
    let mut matches = Vec::new();
    for (workload, fields) in workloads {
        let matches_launch = match (compose, compose_context(fields)) {
            (Some((project, service, directory)), Some((p, s, d))) => {
                project == p && service == s && !matches!((directory,d),(Some(a),Some(b)) if a!=b)
            }
            (Some((project, service, directory)), None) if compose_only => {
                // A readable contradiction excludes a workload; unreadable launch fields do not.
                if field_text(fields, "workload_kind")
                    .is_some_and(|kind| kind != wire::WorkloadKind::Compose.as_str_name())
                    || field_text(fields, "compose_project").is_some_and(|value| value != project)
                    || field_text(fields, "compose_service").is_some_and(|value| value != service)
                    || matches!((directory, field_text(fields, "working_directory")), (Some(a), Some(b)) if a != b)
                {
                    continue;
                }
                if ["workload_kind", "compose_project", "compose_service"]
                    .iter()
                    .any(|name| !context.field(*workload, K::Workload as i32, name, false))
                {
                    return Err(Error::Denied);
                }
                false
            }
            (None, None)
                if !compose_only
                    && field_text(&node.fields, "workload_kind") == Some(standalone)
                    && field_text(fields, "workload_kind") == Some(standalone) =>
            {
                field_text(&node.fields, "name")
                    .is_some_and(|name| field_text(fields, "name") == Some(name))
            }
            _ => false,
        };
        if !matches_launch {
            continue;
        }
        if let Some((_, _, directory)) = compose
            && (compose_only || directory.is_some())
            && !context.field(*workload, K::Workload as i32, "working_directory", false)
        {
            // Restricted evidence is unknown. Automatic adoption must abstain
            // instead of creating a duplicate; review may offer other matches.
            if compose_only {
                return Err(Error::Denied);
            }
            continue;
        }
        matches.push(*workload);
    }
    Ok(matches)
}

fn complete_docker(report: &api::HostReport) -> bool {
    report
        .coverage
        .iter()
        .any(|item| item.module == "docker" && item.status == "verified")
}

fn field_text<'a>(fields: &'a [wire::Field], name: &str) -> Option<&'a str> {
    fields.iter().find_map(|field| match &field.value {
        Some(wire::field::Value::Text(value)) if field.name == name && !value.is_empty() => {
            Some(value.as_str())
        }
        _ => None,
    })
}

pub(super) fn docker_workload(node: &api::HostFinding) -> bool {
    if node.kind != K::Workload as i32 {
        return false;
    }
    let Some(runtime) = node.parent.as_deref() else {
        return false;
    };
    let Some(daemon) = runtime.strip_prefix("docker/") else {
        return false;
    };
    let Some(id) = node
        .key
        .strip_prefix(runtime)
        .and_then(|suffix| suffix.strip_prefix("/workload/"))
    else {
        return false;
    };
    [daemon, id]
        .iter()
        .all(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn compose_context(fields: &[wire::Field]) -> Option<(&str, &str, Option<&str>)> {
    if field_text(fields, "workload_kind") != Some(wire::WorkloadKind::Compose.as_str_name()) {
        return None;
    }
    Some((
        field_text(fields, "compose_project")?,
        field_text(fields, "compose_service")?,
        field_text(fields, "working_directory"),
    ))
}

impl Tx<'_> {
    // Restrict the candidate index to installations owned by the selected
    // branch before applying the page limit. Walk only ownership paths that
    // can reach a runtime; the frontier and visited set share a fixed budget.
    fn recreation_runtimes(
        &self,
        context: &Context,
        roots: &[wire::AssetRef],
        indicators_only: bool,
    ) -> Result<BTreeSet<AssetRef>> {
        if indicators_only {
            let keys = roots
                .iter()
                .map(|root| parse_target(Some(root)).map(|target| text(asset_key(target))))
                .collect::<Result<Vec<_>>>()?;
            let mut values = HashMap::from([("keys".into(), Value::Array(keys))]);
            let owner =
                assets::browse_clause(context, &mut values, Some(true), &[], &[K::Workload]);
            let path = assets::ownership_match(false, true, &[]);
            return self.query(&format!("UNWIND $keys AS key {path} WHERE a.parent='assets' AND a.adoption={} AND {owner} RETURN DISTINCT {{asset:p.asset,incarnation:p.incarnation}} AS p LIMIT {}", wire::Adoption::Adopted as i32, MAX_PAGE+1), Some(values))?
                .iter().map(target).collect();
        }
        let kinds = [
            K::Site,
            K::Location,
            K::Rack,
            K::Device,
            K::VirtualMachine,
            K::SoftwareInstallation,
            K::Workload,
            K::Container,
            K::Service,
            K::PhysicalPosition,
            K::PhysicalComponent,
            K::Port,
        ];
        let mut frontier = BTreeSet::new();
        let mut runtimes = BTreeSet::new();
        for root in roots {
            let reference = parse_target(Some(root))?;
            let row = self.visible_asset(context, reference)?;
            let kind = K::try_from(number(&row, "kind")? as i32).map_err(|_| Error::Corrupt)?;
            if kind == K::Workload {
                match self.container_binding(context, reference, R::RunsOn, false) {
                    Ok(Some(runtime)) => {
                        runtimes.insert(runtime);
                    }
                    Ok(None) | Err(Error::Denied | Error::Missing) => (),
                    Err(error) => return Err(error),
                }
            } else if kind == K::SoftwareInstallation {
                runtimes.insert(reference);
                frontier.insert(asset_key(reference));
            } else if kinds.contains(&kind) {
                frontier.insert(asset_key(reference));
            }
        }
        let mut seen = BTreeSet::new();
        while !frontier.is_empty() {
            seen.extend(frontier.iter().cloned());
            let mut next = BTreeSet::new();
            for reverse in [false, true] {
                let mut values = HashMap::new();
                let owner = assets::browse_clause(context, &mut values, Some(reverse), &[], &kinds);
                let path = assets::ownership_match(true, reverse, &[]);
                values.insert(
                    "keys".into(),
                    Value::Array(frontier.iter().map(text).collect()),
                );
                let rows=self.query(&format!("UNWIND $keys AS key {path} WHERE a.parent='assets' AND a.adoption={} AND {owner} RETURN {{key:a.key,asset:a.asset,incarnation:a.incarnation,kind:a.kind}} AS p LIMIT 2049",wire::Adoption::Adopted as i32),Some(values))?;
                if rows.len() > MAX_CHILDREN {
                    return Err(Error::Limit);
                }
                for row in rows {
                    let key = string(&row, "key")?;
                    if seen.contains(&key) {
                        continue;
                    }
                    if number(&row, "kind")? == K::SoftwareInstallation as u64 {
                        runtimes.insert(target(&row)?);
                    }
                    next.insert(key);
                    if seen.len() + next.len() > MAX_CHILDREN {
                        return Err(Error::Limit);
                    }
                }
            }
            frontier = next;
        }
        Ok(runtimes)
    }

    fn recreation_report(row: &Properties, now: u64) -> Result<api::HostReport> {
        if row.get("layer").and_then(Value::as_str) != Some(CANDIDATE_LAYER) {
            return Err(Error::Missing);
        }
        if row.get("action").and_then(Value::as_str) == Some("dismissed") {
            return Err(Error::Missing);
        }
        if number(row, "expires")? <= now {
            return Err(Error::Expired);
        }
        let mut report =
            api::HostReport::decode(binary(row, "payload")?).map_err(|_| Error::Corrupt)?;
        report.boot_basis = string(row, "vtext")?;
        let [workload, instance] = report.findings.as_slice() else {
            return Err(Error::Corrupt);
        };
        if !docker_instance(instance, workload) {
            return Err(Error::Corrupt);
        }
        Ok(report)
    }

    fn recreation_evidence(
        &self,
        context: &Context,
        row: &Properties,
        report: api::HostReport,
    ) -> Result<CandidateEvidence> {
        let source_ref = string(row, "owner")?;
        let root = self.get(&source_ref)?.ok_or(Error::Missing)?;
        let host = target(&root)?;
        let source = string(&root, "source")?;
        let importer = string(&root, "caller")?;
        let host_row = self.visible_asset(context, host)?;
        let host_kind = number(&host_row, "kind")? as i32;
        if !context.field(host, host_kind, "identity_evidence", false)
            || source_ref != mapping(&importer, &source, &report.source_basis, "hardware")
        {
            return Err(Error::Denied);
        }
        let runtime = target(row)?;
        let runtime_key = report.findings[1]
            .runtime
            .as_deref()
            .ok_or(Error::Corrupt)?;
        let mapped = self
            .get(&mapping(
                &importer,
                &source,
                &report.source_basis,
                runtime_key,
            ))?
            .ok_or(Error::Missing)?;
        if target(&mapped)? != runtime {
            return Err(Error::Conflict);
        }
        self.visible_asset(context, runtime)?;
        if !self
            .owned_focuses(context, &[target_wire(host)], &[runtime])?
            .contains(&runtime)
        {
            return Err(Error::Denied);
        }
        Ok(CandidateEvidence {
            report,
            runtime,
            source,
            importer,
            dismiss_allowed: context.field(host, host_kind, "identity_evidence", true),
        })
    }

    fn candidate_workloads(
        &self,
        context: &Context,
        runtime: AssetRef,
        workload: &api::HostFinding,
        scope: AssociationScope<'_>,
        cached: &mut Option<(AssetRef, WorkloadLookup)>,
    ) -> Result<Vec<AssetRef>> {
        if cached
            .as_ref()
            .is_none_or(|(cached_runtime, _)| *cached_runtime != runtime)
        {
            let selected = match scope {
                AssociationScope::Workloads(roots) => Some(roots),
                AssociationScope::Branch(roots)
                    if roots.is_empty()
                        || self
                            .owned_focuses(context, roots, &[runtime])?
                            .contains(&runtime) =>
                {
                    None
                }
                AssociationScope::Branch(roots) => Some(roots),
            };
            let fields = self.runtime_workload_fields(context, runtime, selected)?;
            *cached = Some((runtime, fields));
        }
        let (_, fields) = cached.as_ref().ok_or(Error::Corrupt)?;
        matching_workloads(
            context,
            fields.as_ref().ok_or(Error::Limit)?,
            workload,
            false,
        )
    }

    fn candidate_fields_visible(
        &self,
        context: &Context,
        evidence: &CandidateEvidence,
    ) -> Result<Option<AssetRef>> {
        let fields = &evidence.report.findings[1].fields;
        let existing = self.recorded_runtime_instance(evidence.runtime, fields)?;
        if let Some(target) = existing {
            self.visible_asset(context, target)?;
            if !context.field(target, K::Container as i32, "relations", false)
                || fields
                    .iter()
                    .any(|field| !context.field(target, K::Container as i32, &field.name, false))
            {
                return Err(Error::Denied);
            }
        } else if fields.iter().any(|field| {
            !context.grants.iter().any(|grant| {
                (matches!(grant.scope, Scope::All)
                    || matches!(&grant.scope,Scope::Kinds(kinds) if kinds.contains(&K::Container)))
                    && grant.read.contains(&field.name)
            })
        }) {
            return Err(Error::Denied);
        }
        Ok(existing)
    }

    fn former_instances(
        &self,
        context: &Context,
        workload: AssetRef,
        runtime: AssetRef,
        existing: Option<AssetRef>,
    ) -> Result<Vec<api::Item>> {
        let mut items = BTreeMap::new();
        for (_, child, relation) in
            self.context_edges(context, &BTreeSet::from([asset_key(workload)]), true)?
        {
            if number(&child, "kind")? != K::Container as u64 || relation.kind != R::Contains as i32
            {
                continue;
            }
            let instance = target(&child)?;
            // Retirement requires reviewing the current lifecycle as well as
            // the identity. Exclude unreadable lifecycle uniformly.
            if Some(instance) == existing
                || !context.field(instance, K::Container as i32, "lifecycle", false)
            {
                continue;
            }
            items.insert(
                asset_key(instance),
                (
                    instance,
                    api::Item {
                        target: Some(target_wire(instance)),
                        kind: K::Container as i32,
                        revision: number(&child, "revision")?,
                        fields: Vec::new(),
                    },
                ),
            );
        }
        if items.is_empty()
            || !context.field(runtime, K::SoftwareInstallation as i32, "relations", false)
        {
            return Ok(Vec::new());
        }
        let runtime_bindings = self.query(
            "UNWIND $keys AS key MATCH (a:OmRow {key:key})-[:OmRelationFrom]->(r:OmRow)-[:OmRelationTo]->(p:OmRow {key:$runtime}) WHERE r.kind=$kind RETURN properties(r) AS p LIMIT $limit",
            params([
                ("keys", Value::Array(items.keys().map(text).collect())),
                ("runtime", text(asset_key(runtime))),
                ("kind", int(R::RunsOn as u64)?),
                ("limit", int((items.len() + 1) as u64)?),
            ]),
        )?;
        if runtime_bindings.len() > items.len() {
            return Err(Error::Conflict);
        }
        let mut bound = BTreeSet::new();
        for row in runtime_bindings {
            let relation = inventory::relation_projection(&row)?;
            if parse_target(relation.to.as_ref())? == runtime {
                bound.insert(parse_target(relation.from.as_ref())?);
            }
        }
        items.retain(|_, (instance, _)| bound.contains(instance));
        let fields = [
            "name",
            "runtime_object_id",
            "runtime_lifetime",
            "image_digest",
            "lifecycle",
        ];
        let keys = items
            .iter()
            .flat_map(|(key, (instance, _))| {
                fields
                    .iter()
                    .filter(move |name| context.field(*instance, K::Container as i32, name, false))
                    .map(move |name| text(format!("{key}/intent/{name}")))
            })
            .collect::<Vec<_>>();
        if !keys.is_empty() {
            let rows = self.query(
                "UNWIND $keys AS key MATCH (n:OmRow {key:key}) RETURN properties(n) AS p LIMIT $limit",
                params([("limit", int((keys.len() + 1) as u64)?), ("keys", Value::Array(keys))]),
            )?;
            for row in rows {
                let (_, item) = items
                    .get_mut(&string(&row, "parent")?)
                    .ok_or(Error::Corrupt)?;
                item.fields.push(inventory::read_field(&row)?);
            }
        }
        let mut instances = Vec::new();
        for (_, item) in items.into_values() {
            if matches!(
                field_text(&item.fields, "lifecycle").and_then(wire::AssetLifecycle::from_str_name),
                Some(wire::AssetLifecycle::Retired | wire::AssetLifecycle::Disposed)
            ) {
                continue;
            }
            instances.push(item);
            if instances.len() > 25 {
                return Err(Error::Limit);
            }
        }
        Ok(instances)
    }

    fn project_recreation(
        &self,
        context: &Context,
        working: &api::WorkingContext,
        row: &Properties,
        now: u64,
        cached: &mut Option<(AssetRef, WorkloadLookup)>,
        previous: Option<&api::ContainerRecreationCandidate>,
    ) -> Result<Option<api::ContainerRecreationCandidate>> {
        let report = Self::recreation_report(row, now)?;
        let workloads = match self.candidate_workloads(
            context,
            target(row)?,
            &report.findings[0],
            AssociationScope::Branch(&working.roots),
            cached,
        ) {
            Ok(workloads) if workloads.is_empty() => return Ok(None),
            Ok(workloads) if workloads.len() <= 8 => workloads,
            Ok(_) | Err(Error::Limit) => Vec::new(),
            Err(error) => return Err(error),
        };
        let evidence = self.recreation_evidence(context, row, report)?;
        let existing = self.candidate_fields_visible(context, &evidence)?;
        let runtime = self.placement_item(context, evidence.runtime)?;
        let existing_item = existing
            .map(|target| self.placement_item(context, target))
            .transpose()?;
        // The same read transaction can reuse a previous page item's association
        // when the runtime, existing instance and workload identities all match.
        let previous = previous.filter(|candidate| {
            candidate
                .runtime
                .as_ref()
                .and_then(|item| item.target.as_ref())
                == runtime.target.as_ref()
                && candidate
                    .existing
                    .as_ref()
                    .and_then(|item| item.target.as_ref())
                    == existing_item.as_ref().and_then(|item| item.target.as_ref())
        });
        let reason = if compose_context(&evidence.report.findings[0].fields).is_some() {
            "Same mapped runtime and Compose project/service; launch labels are supporting evidence"
        } else {
            "Same mapped runtime and workload name; name alone does not establish identity"
        };
        let mut associations = Vec::new();
        for workload in workloads {
            if let Some(association) = previous.and_then(|candidate| {
                candidate.associations.iter().find(|association| {
                    association
                        .workload
                        .as_ref()
                        .and_then(|item| item.target.as_ref())
                        .and_then(|target| AssetRef::try_from(target).ok())
                        == Some(workload)
                        && association
                            .reasons
                            .first()
                            .is_some_and(|value| value == reason)
                })
            }) {
                associations.push(association.clone());
                continue;
            }
            let mut reasons = vec![reason.into()];
            let former = match self.former_instances(context, workload, evidence.runtime, existing)
            {
                Ok(former) => former,
                Err(Error::Limit) => {
                    reasons.push("Too many former instances to list here; leave them unchanged when recording this instance".into());
                    Vec::new()
                }
                Err(error) => return Err(error),
            };
            associations.push(api::ContainerRecreationAssociation {
                workload: Some(self.placement_item(context, workload)?),
                former_instances: former,
                reasons,
            });
        }
        let dismiss_allowed = evidence.dismiss_allowed && !associations.is_empty();
        Ok(Some(api::ContainerRecreationCandidate {
            id: string(row, "key")?,
            observed_at: number(row, "observed")?,
            runtime: Some(runtime),
            fields: evidence.report.findings[1].fields.clone(),
            associations,
            existing: existing_item,
            source: evidence.source,
            dismiss_allowed,
        }))
    }

    fn recreation_indicators(
        &self,
        context: &Context,
        working: &api::WorkingContext,
        rows: &[Properties],
        now: u64,
    ) -> Result<BTreeSet<AssetRef>> {
        let mut indicated = BTreeSet::new();
        let mut cached = None;
        for row in rows {
            let result = (|| {
                let report = Self::recreation_report(row, now)?;
                let mut workloads = self.candidate_workloads(
                    context,
                    target(row)?,
                    &report.findings[0],
                    AssociationScope::Workloads(&working.roots),
                    &mut cached,
                )?;
                workloads.retain(|workload| !indicated.contains(workload));
                if !workloads.is_empty() {
                    // Resolve source custody and candidate-field permissions
                    // before exposing any matching workload indicator.
                    let evidence = self.recreation_evidence(context, row, report)?;
                    self.candidate_fields_visible(context, &evidence)?;
                    indicated.extend(workloads);
                }
                Ok(())
            })();
            match result {
                Ok(()) | Err(Error::Missing | Error::Denied | Error::Expired | Error::Conflict) => {
                }
                Err(error) => return Err(error),
            }
            if indicated.len() == working.roots.len() {
                break;
            }
        }
        Ok(indicated)
    }

    pub(in crate::disk::workspace) fn prepare_discovered_recording(
        &self,
        context: &Context,
        request: &mut api::ContainerRecording,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<()> {
        let Some(reference) = request.discovery_candidate.as_deref() else {
            return Ok(());
        };
        if request.runtime.is_some() || !request.fields.is_empty() {
            return Err(Error::Invalid);
        }
        candidate_ref(reference)?;
        let row = self.get(reference)?.ok_or(Error::Expired)?;
        let evidence =
            self.recreation_evidence(context, &row, Self::recreation_report(&row, now)?)?;
        let workload = parse_target(request.workload.as_ref())?;
        self.selection(context, working, false)?;
        let roots = working
            .focus
            .as_ref()
            .map(std::slice::from_ref)
            .unwrap_or(&working.roots);
        let workloads = self.candidate_workloads(
            context,
            evidence.runtime,
            &evidence.report.findings[0],
            AssociationScope::Branch(roots),
            &mut None,
        )?;
        if workloads.len() > 8 {
            return Err(Error::Limit);
        }
        if !workloads.contains(&workload) {
            return Err(Error::Denied);
        }
        let existing = self.candidate_fields_visible(context, &evidence)?;
        if request.existing != existing.map(target_wire) {
            return Err(Error::Conflict);
        }
        if request.retire_old {
            let former = parse_target(request.source.as_ref())?;
            if !self
                .former_instances(context, workload, evidence.runtime, existing)?
                .iter()
                .any(|item| item.target == Some(target_wire(former)))
            {
                return Err(Error::Conflict);
            }
        } else if request.source != request.workload {
            return Err(Error::Invalid);
        }
        request.runtime = Some(target_wire(evidence.runtime));
        request.fields = evidence.report.findings[1].fields.clone();
        Ok(())
    }

    pub(in crate::disk::workspace) fn finish_discovered_recording(
        &mut self,
        context: &Context,
        request: &api::ContainerRecording,
        instance: AssetRef,
        now: u64,
    ) -> Result<()> {
        let Some(reference) = request.discovery_candidate.as_deref() else {
            return Ok(());
        };
        let row = self.get(reference)?.ok_or(Error::Expired)?;
        let evidence =
            self.recreation_evidence(context, &row, Self::recreation_report(&row, now)?)?;
        let observed = number(&row, "observed")?;
        let report = &evidence.report;
        let [workload_node, instance_node] = report.findings.as_slice() else {
            return Err(Error::Corrupt);
        };
        let workload = parse_target(request.workload.as_ref())?;
        let workload_mapping = mapping(
            &evidence.importer,
            &evidence.source,
            &report.source_basis,
            &workload_node.key,
        );
        for (node, target) in [(workload_node, workload), (instance_node, instance)] {
            let mapping_key = mapping(
                &evidence.importer,
                &evidence.source,
                &report.source_basis,
                &node.key,
            );
            if let Some(prior) = self.get(&mapping_key)? {
                if super::super::super::target(&prior)? != target {
                    return Err(Error::Conflict);
                }
                continue;
            }
            let mut data = target_props(target);
            data.extend(props([
                ("source", text(&evidence.source)),
                ("observed", int(observed)?),
                (
                    "digest",
                    Value::Binary(field_checkpoint_digest(&node.fields)),
                ),
                ("vtext", text(&report.boot_basis)),
            ]));
            if node.kind == K::Container as i32 {
                // This source-local workload key belongs to this exact instance.
                // Removing it releases the alias without touching the workload.
                data.insert(
                    "owner".into(),
                    text(instance_mapping_owner(&workload_mapping, workload)),
                );
            }
            self.put_host_mapping(
                context,
                &mapping_key,
                target,
                K::try_from(node.kind).map_err(|_| Error::Corrupt)?,
                data,
                None,
            )?;
        }
        self.delete(reference)?;
        Ok(())
    }

    fn recreation_pairs<'a>(
        &self,
        context: &Context,
        request: &'a api::HostImport,
        importer: &str,
        retained: &BTreeSet<String>,
    ) -> Result<Vec<FindingPair<'a>>> {
        let report = request.report.as_deref().ok_or(Error::Invalid)?;
        let Some(refresh) = request.refresh.as_ref() else {
            return Ok(Vec::new());
        };
        if report.source_basis.is_empty() {
            return Ok(Vec::new());
        }
        let selected = request
            .selection
            .iter()
            .map(|value| value.key.as_str())
            .collect::<BTreeSet<_>>();
        let findings = report
            .findings
            .iter()
            .map(|node| (node.key.as_str(), node))
            .collect::<BTreeMap<_, _>>();
        let mapping_keys =
            |key: &str| mapping(importer, &request.source, &report.source_basis, key);
        let keys = report
            .findings
            .iter()
            .filter(|node| {
                node.key.starts_with("docker/")
                    && (node.kind == K::Container as i32
                        || node.kind == K::SoftwareInstallation as i32)
            })
            .map(|node| text(mapping_keys(&node.key)))
            .collect::<Vec<_>>();
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mapped = self
            .query(
                "UNWIND $keys AS key MATCH (n:OmRow {key:key}) RETURN properties(n) AS p LIMIT 129",
                params([("keys", Value::Array(keys))]),
            )?
            .into_iter()
            .map(|row| Ok((string(&row, "key")?, target(&row)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut runtime_workloads = BTreeMap::new();
        let mut pairs = Vec::new();
        for instance in &report.findings {
            let Some(workload) = instance
                .parent
                .as_deref()
                .and_then(|parent| findings.get(parent))
                .copied()
            else {
                continue;
            };
            if !docker_instance(instance, workload) || selected.contains(instance.key.as_str()) {
                continue;
            }
            // Only the fields emitted by the native Docker workload/instance
            // collector may enter this contextual review.
            if workload.fields.iter().any(|field| {
                !matches!(
                    field.name.as_str(),
                    "name"
                        | "workload_kind"
                        | "compose_project"
                        | "compose_service"
                        | "working_directory"
                )
            }) || instance.fields.iter().any(|field| {
                !matches!(
                    field.name.as_str(),
                    "name" | "runtime_object_id" | "runtime_lifetime" | "image_digest"
                )
            }) {
                continue;
            }
            for node in [workload, instance] {
                let mut names = BTreeSet::new();
                for field in &node.fields {
                    if !names.insert(&field.name) {
                        return Err(Error::Invalid);
                    }
                    self.validate_field(node.kind, field)?;
                }
            }
            let runtime_key = instance.runtime.as_deref().ok_or(Error::Corrupt)?;
            if !selected.contains(runtime_key) || !findings.contains_key(runtime_key) {
                continue;
            }
            if mapped.contains_key(&mapping_keys(&instance.key)) {
                continue;
            }
            let Some(&runtime) = mapped.get(&mapping_keys(runtime_key)) else {
                continue;
            };
            // A known proposal can be reattested by its source even when the
            // refresher cannot inspect the associated workload. New evidence
            // may remain unresolved when the association budget is exhausted.
            if !retained.contains(&candidate_key(&refresh.source_ref, &instance.key)) {
                let fields = match runtime_workloads.entry(runtime) {
                    std::collections::btree_map::Entry::Occupied(value) => value.into_mut(),
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(self.runtime_workload_fields(context, runtime, None)?)
                    }
                };
                if let Some(fields) = fields.as_ref()
                    && matching_workloads(context, fields, workload, false)?.is_empty()
                {
                    continue;
                }
            }
            pairs.push(FindingPair {
                workload,
                instance,
                runtime,
            });
        }
        Ok(pairs)
    }

    pub(super) fn recreation_context_keys(
        &self,
        context: &Context,
        request: &api::HostImport,
        importer: &str,
    ) -> Result<BTreeSet<String>> {
        let refresh = request.refresh.as_ref().ok_or(Error::Invalid)?;
        let retained = self
            .fact_rows(
                &candidate_parent(&refresh.source_ref),
                MAX_SOURCE_CANDIDATES,
            )?
            .into_iter()
            .map(|row| string(&row, "key"))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut keys = BTreeSet::new();
        for pair in self.recreation_pairs(context, request, importer, &retained)? {
            keys.insert(pair.workload.key.clone());
            keys.insert(pair.instance.key.clone());
        }
        Ok(keys)
    }

    pub(super) fn capture_recreations(
        &mut self,
        context: &Context,
        request: &api::HostImport,
        importer: &str,
        now: u64,
    ) -> Result<bool> {
        let Some(refresh) = &request.refresh else {
            return Ok(false);
        };
        let report = request.report.as_deref().ok_or(Error::Invalid)?;
        let parent = candidate_parent(&refresh.source_ref);
        let previous = self.fact_rows(&parent, MAX_SOURCE_CANDIDATES)?;
        let selected = request
            .selection
            .iter()
            .map(|node| node.key.as_str())
            .collect::<BTreeSet<_>>();
        let retained = report
            .findings
            .iter()
            .filter(|node| {
                node.kind == K::Container as i32 && !selected.contains(node.key.as_str())
            })
            .map(|node| candidate_key(&refresh.source_ref, &node.key))
            .collect::<BTreeSet<_>>();
        let expires = now
            .checked_add(self.store.policy.review_age_ms)
            .ok_or(Error::Limit)?;
        let known = previous
            .iter()
            .map(|row| string(row, "key"))
            .collect::<Result<BTreeSet<_>>>()?;
        let pairs = self.recreation_pairs(context, request, importer, &known)?;
        // Reclaim superseded rows before admitting optional new review candidates.
        let mut complete_runtimes = BTreeSet::new();
        if complete_docker(report) {
            for selected in &request.selection {
                if report.findings.iter().any(|finding| {
                    finding.key == selected.key
                        && finding.kind == K::SoftwareInstallation as i32
                        && finding.key.starts_with("docker/")
                }) && let Some(mapped) = self.get(&mapping(
                    importer,
                    &request.source,
                    &report.source_basis,
                    &selected.key,
                ))? {
                    complete_runtimes.insert(target(&mapped)?);
                }
            }
        }
        let mut count = previous.len();
        for old in &previous {
            let key = string(old, "key")?;
            if !retained.contains(&key)
                && complete_runtimes.contains(&target(old)?)
                && number(old, "observed")? <= report.observed_at
            {
                self.delete(&key)?;
                count -= 1;
            }
        }
        let mut omitted = false;
        for pair in pairs {
            let key = candidate_key(&refresh.source_ref, &pair.instance.key);
            let prior = previous
                .iter()
                .find(|row| row.get("key").and_then(Value::as_str) == Some(key.as_str()));
            if prior.is_none() && count == MAX_SOURCE_CANDIDATES {
                omitted = true;
                continue;
            }
            let evidence = api::HostReport {
                version: report.version,
                platform: report.platform.clone(),
                source_basis: report.source_basis.clone(),
                findings: vec![pair.workload.clone(), pair.instance.clone()],
                ..Default::default()
            };
            let mut material = evidence.clone();
            material.findings[0]
                .fields
                .sort_by(|a, b| a.name.cmp(&b.name));
            material.findings[1]
                .fields
                .sort_by(|a, b| a.name.cmp(&b.name));
            let digest = Sha256::digest(material.encode_to_vec()).to_vec();
            if let Some(prior) = prior {
                let observed = number(prior, "observed")?;
                if observed > report.observed_at {
                    return Err(Error::Conflict);
                }
                if observed == report.observed_at && binary(prior, "digest")? != digest {
                    return Err(Error::Conflict);
                }
                if binary(prior, "digest")? == digest && observed == report.observed_at {
                    continue;
                }
                if binary(prior, "digest")? == digest
                    && prior.get("action").and_then(Value::as_str) != Some("dismissed")
                    && target(prior)? == pair.runtime
                {
                    // Fixed-width freshness properties use the engine's property delta path.
                    // The charged size and the material payload stay unchanged.
                    if let Some(capture) = &mut self.inverse {
                        capture.record(&key, Some(prior), Class::Review)?;
                    }
                    self.store.db.execute_in_transaction(
                        self.id.ok_or(Error::Corrupt)?,
                        "MATCH (n:OmRow {key:$key}) SET n += $freshness",
                        params([
                            ("key", text(&key)),
                            (
                                "freshness",
                                Value::Map(props([
                                    ("observed", int(report.observed_at)?),
                                    ("expires", int(expires)?),
                                    ("vtext", text(&report.boot_basis)),
                                ])),
                            ),
                        ]),
                    )?;
                    self.changed = true;
                    continue;
                }
            }
            let mut row = target_props(pair.runtime);
            row.extend(props([
                ("layer", text(CANDIDATE_LAYER)),
                ("owner", text(&refresh.source_ref)),
                ("observed", int(report.observed_at)?),
                ("digest", Value::Binary(digest.clone())),
            ]));
            let class = if prior.is_some_and(|row| {
                row.get("digest") == Some(&Value::Binary(digest))
                    && row.get("action").and_then(Value::as_str) == Some("dismissed")
            }) {
                row.insert("action".into(), text("dismissed"));
                Class::Inventory
            } else {
                row.insert("expires".into(), int(expires)?);
                row.insert("vtext".into(), text(&report.boot_basis));
                row.insert("payload".into(), Value::Binary(evidence.encode_to_vec()));
                Class::Review
            };
            if self
                .put_projection_if_capacity(&key, &parent, class, row, prior)?
                .is_some()
            {
                if prior.is_none() {
                    count += 1;
                }
            } else {
                omitted = true;
                // A superseded proposal cannot remain actionable on stale evidence.
                if prior.is_some() {
                    self.delete(&key)?;
                    count -= 1;
                }
            }
        }
        Ok(omitted)
    }

    pub(in crate::disk::workspace) fn retire_source_recreations(
        &mut self,
        source: &str,
    ) -> Result<()> {
        for row in self.fact_rows(&candidate_parent(source), MAX_SOURCE_CANDIDATES)? {
            self.delete(&string(&row, "key")?)?;
        }
        Ok(())
    }

    pub(in crate::disk) fn reclaim_optional_recreation_capacity(
        &mut self,
        old: Option<&Properties>,
        new: &Properties,
    ) -> Result<()> {
        // Required Review custody has priority over disposable discovery detail.
        // No reserved quota or dismissal history is consumed by this path.
        let fits = |tx: &Self| match tx
            .projected_usage(old, Some(new))
            .and_then(|usage| tx.validate_usage(&usage))
        {
            Ok(()) => Ok(true),
            Err(Error::Limit) => Ok(false),
            Err(error) => Err(error),
        };
        let size = number(new, "size")?;
        if size > self.store.policy.classes[Class::Review as usize].bytes
            || size > self.store.policy.total_bytes
        {
            return Err(Error::Limit);
        }
        let limit = self.store.policy.batch_rows;
        loop {
            let rows = self.raw(
                "MATCH (n:OmRow {layer:$layer}) WHERE n.class=$class AND n.action IS NULL AND n.key<>$key RETURN n.key AS key ORDER BY n.expires,n.key LIMIT $limit",
                HashMap::from([
                    ("layer".into(), text(CANDIDATE_LAYER)),
                    ("class".into(), int(Class::Review as u64)?),
                    ("key".into(), text(string(new, "key")?)),
                    ("limit".into(), int(u64::from(limit))?),
                ]),
            )?;
            if rows.is_empty() {
                return Err(Error::Limit);
            }
            for row in rows {
                self.delete(&string(&row, "key")?)?;
                if fits(self)? {
                    return Ok(());
                }
            }
        }
    }

    pub(in crate::disk::workspace) fn retire_instance_workload_mapping(
        &mut self,
        owner: &str,
    ) -> Result<()> {
        let (alias, original) = owner.split_once('|').ok_or(Error::Corrupt)?;
        let original = network::groups::reference(original)?;
        let Some(row) = self.get(alias)? else {
            return Ok(());
        };
        let workload = target(&row)?;
        if workload != original {
            return Ok(());
        }
        if !alias.starts_with("host-mapping/")
            || string(&row, "parent")? != format!("{}/host-mappings", asset_key(workload))
        {
            return Err(Error::Corrupt);
        }
        if let Some(source) = row.get("authority").and_then(Value::as_str) {
            let key = asset_key(workload);
            let prefix = format!("{key}/observed/{source}/");
            for entry in self.children(&key)? {
                let observed = string(&entry, "key")?;
                if observed.starts_with(&prefix) {
                    self.delete(&observed)?;
                }
            }
        }
        self.delete(alias)
    }

    pub(in crate::disk::workspace) fn retire_runtime_recreations(
        &mut self,
        runtime: AssetRef,
    ) -> Result<()> {
        // The per-source retention bound is not a bound on a runtime's combined candidates.
        let limit = self.store.policy.batch_rows;
        loop {
            let rows = self.raw(
                "MATCH (n:OmRow {asset:$asset}) WHERE n.layer=$layer AND n.incarnation=$incarnation RETURN n.key AS key LIMIT $limit",
                HashMap::from([
                    ("asset".into(), text(runtime.asset.to_string())),
                    ("incarnation".into(), text(runtime.incarnation.to_string())),
                    ("layer".into(), text(CANDIDATE_LAYER)),
                    ("limit".into(), int(u64::from(limit))?),
                ]),
            )?;
            let complete = rows.len() < usize::from(limit);
            for row in rows {
                self.delete(&string(&row, "key")?)?;
            }
            if complete {
                return Ok(());
            }
        }
    }

    /// Only current workloads attached to this exact runtime are candidates.
    /// Compose labels describe launch context, not a container's identity.
    pub(super) fn recreation_workloads(
        &self,
        context: &Context,
        runtime: AssetRef,
        node: &api::HostFinding,
        compose_only: bool,
    ) -> Result<Vec<AssetRef>> {
        if !docker_workload(node) {
            return Ok(Vec::new());
        }
        let compose = compose_context(&node.fields);
        if compose_only && compose.is_none() {
            return Ok(Vec::new());
        }
        matching_workloads(
            context,
            &self
                .runtime_workload_fields(context, runtime, None)?
                .ok_or(Error::Limit)?,
            node,
            compose_only,
        )
    }

    fn runtime_workload_fields(
        &self,
        context: &Context,
        runtime: AssetRef,
        selected: Option<&[wire::AssetRef]>,
    ) -> Result<WorkloadLookup> {
        let runtime_row = self.visible_asset(context, runtime)?;
        if number(&runtime_row, "kind")? != K::SoftwareInstallation as u64
            || !context.field(runtime, K::SoftwareInstallation as i32, "relations", false)
        {
            return Ok(Some(Vec::new()));
        }
        // A workload's owning runtime is its only structural parent. If the
        // runtime is outside the selection, only explicitly selected workloads
        // can match. Apply that selection before the retrieval bound.
        let keys = match selected {
            Some(roots) => roots
                .iter()
                .map(|root| parse_target(Some(root)).map(|target| text(asset_key(target))))
                .collect::<Result<Vec<_>>>()?,
            None => vec![text(asset_key(runtime))],
        };
        let mut values = HashMap::from([
            ("keys".into(), Value::Array(keys)),
            ("runtime".into(), text(asset_key(runtime))),
            ("limit".into(), int((MAX_IMPORT + 1) as u64)?),
        ]);
        let owner = assets::browse_clause(context, &mut values, Some(true), &[], &[K::Workload]);
        let path = assets::ownership_match(selected.is_none(), true, &[]);
        let rows = self.query(
            &format!("UNWIND $keys AS key {path} WHERE p.key=$runtime AND a.parent='assets' AND a.adoption={} AND {owner} RETURN DISTINCT {{asset:a.asset,incarnation:a.incarnation}} AS p LIMIT $limit", wire::Adoption::Adopted as i32),
            Some(values),
        )?;
        let workloads = rows.iter().map(target).collect::<Result<BTreeSet<_>>>()?;
        if workloads.len() > MAX_IMPORT {
            return Ok(None);
        }
        let names = [
            "workload_kind",
            "compose_project",
            "compose_service",
            "working_directory",
            "name",
        ];
        let keys = workloads
            .iter()
            .flat_map(|workload| {
                names
                    .iter()
                    .filter(|name| context.field(*workload, K::Workload as i32, name, false))
                    .map(|name| text(format!("{}/intent/{name}", asset_key(*workload))))
            })
            .collect::<Vec<_>>();
        if keys.is_empty() {
            return Ok(Some(
                workloads
                    .into_iter()
                    .map(|workload| (workload, Vec::new()))
                    .collect(),
            ));
        }
        let rows = self.query(
            "UNWIND $keys AS key MATCH (n:OmRow {key:key}) RETURN properties(n) AS p LIMIT 641",
            params([("keys", Value::Array(keys))]),
        )?;
        let mut fields = BTreeMap::<String, Vec<wire::Field>>::new();
        for row in rows {
            fields
                .entry(string(&row, "parent")?)
                .or_default()
                .push(inventory::read_field(&row)?);
        }
        let mut entries = Vec::new();
        for workload in workloads {
            entries.push((
                workload,
                fields.remove(&asset_key(workload)).unwrap_or_default(),
            ));
        }
        Ok(Some(entries))
    }
}

impl Store {
    pub(in crate::disk::workspace) fn workspace_container_recreations(
        &self,
        context: &Context,
        request: api::ContainerRecreationQuery,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let tx = self.begin()?;
        tx.selection(context, working, false)?;
        let page_size = request.page_size.unwrap_or(25) as usize;
        if !(1..=25).contains(&page_size)
            || (request.indicators_only && request.page_size.is_some())
        {
            return Err(Error::Invalid);
        }
        if request.indicators_only
            && (working.focus.is_some()
                || working.roots.is_empty()
                || working.roots.len() > MAX_PAGE)
        {
            return Err(Error::Invalid);
        }
        let mut scope = working.clone();
        scope.expected = None;
        if let Some(focus) = scope.focus.take() {
            scope.roots = vec![focus];
        }
        let revision = number(&tx.root, "revision")?;
        let mut hash = Sha256::new();
        hash.update(context.actor.as_bytes());
        hash.update(context.authority_revision.to_be_bytes());
        hash.update(revision.to_be_bytes());
        hash.update([u8::from(request.indicators_only)]);
        hash.update((page_size as u32).to_be_bytes());
        hash.update(scope.encode_to_vec());
        let fingerprint = base16ct::lower::encode_string(&hash.finalize());
        let after = if let Some(cursor) = request.cursor.as_deref() {
            let (basis, key) = cursor.split_once(':').ok_or(Error::Invalid)?;
            if basis != fingerprint {
                return Err(Error::Conflict);
            }
            candidate_ref(key)?;
            key
        } else {
            ""
        };
        let mut values = HashMap::from([
            ("layer".into(), text(CANDIDATE_LAYER)),
            ("after".into(), text(after)),
            ("now".into(), int(now)?),
        ]);
        let start = if scope.roots.is_empty() {
            "MATCH (n:OmRow {layer:$layer}) WHERE n.key>$after AND n.expires>$now AND n.action IS NULL"
        } else {
            let runtimes =
                tx.recreation_runtimes(context, &scope.roots, request.indicators_only)?;
            if runtimes.is_empty() {
                tx.commit()?;
                return Ok(reply(api::reply::Result::ContainerRecreationPage(
                    api::ContainerRecreationPage {
                        revision,
                        ..Default::default()
                    },
                )));
            }
            values.insert(
                "runtimes".into(),
                Value::Array(
                    runtimes
                        .into_iter()
                        .map(|runtime| Value::Map(target_props(runtime)))
                        .collect(),
                ),
            );
            "UNWIND $runtimes AS runtime MATCH (n:OmRow {asset:runtime.asset}) WHERE n.incarnation=runtime.incarnation AND n.layer=$layer AND n.key>$after AND n.expires>$now AND n.action IS NULL"
        };
        let runtime_visible =
            assets::visible_clause_for(context, Some("relations"), &mut values, "r");
        let host_visible =
            assets::visible_clause_for(context, Some("identity_evidence"), &mut values, "h");
        let adopted = wire::Adoption::Adopted as i32;
        let rows=tx.query(&format!("{start} MATCH (r:OmRow {{asset:n.asset}}), (s:OmRow {{key:n.owner}}), (h:OmRow {{asset:s.asset}}) WHERE r.parent='assets' AND r.incarnation=n.incarnation AND r.adoption={adopted} AND h.parent='assets' AND h.incarnation=s.incarnation AND h.adoption={adopted} AND {runtime_visible} AND {host_visible} RETURN properties(n) AS p ORDER BY n.key LIMIT 129"),Some(values))?;
        if request.indicators_only {
            let indicated =
                tx.recreation_indicators(context, &scope, &rows[..rows.len().min(128)], now)?;
            let next = if indicated.len() < scope.roots.len() && rows.len() > 128 {
                Some(format!("{fingerprint}:{}", string(&rows[127], "key")?))
            } else {
                None
            };
            tx.commit()?;
            return Ok(reply(api::reply::Result::ContainerRecreationPage(
                api::ContainerRecreationPage {
                    revision,
                    indicated_workloads: indicated.into_iter().map(target_wire).collect(),
                    next,
                    ..Default::default()
                },
            )));
        }
        let mut candidates = Vec::new();
        let mut next = None;
        let mut cached = None;
        // Account for the longest continuation and Reply.container_recreation_page envelope.
        let cursor_bytes = fingerprint.len() + 1 + CANDIDATE_PREFIX.len() + 64 + 1 + 64;
        let mut bytes = api::ContainerRecreationPage {
            revision,
            ..Default::default()
        }
        .encoded_len()
            + prost::encoding::key_len(3)
            + prost::length_delimiter_len(cursor_bytes)
            + cursor_bytes;
        let budget = MAX_REPLY_BYTES
            - prost::encoding::key_len(30)
            - prost::length_delimiter_len(MAX_REPLY_BYTES);
        for row in rows.iter().take(128) {
            match tx.project_recreation(context, &scope, row, now, &mut cached, candidates.last()) {
                Ok(Some(candidate)) => {
                    let size = candidate.encoded_len();
                    let addition =
                        prost::encoding::key_len(2) + prost::length_delimiter_len(size) + size;
                    if candidates.len() == page_size || bytes + addition > budget {
                        if candidates.is_empty() {
                            return Err(Error::Limit);
                        }
                        let last: &api::ContainerRecreationCandidate =
                            candidates.last().ok_or(Error::Corrupt)?;
                        next = Some(format!("{fingerprint}:{}", last.id));
                        break;
                    }
                    bytes += addition;
                    candidates.push(candidate);
                }
                Ok(None)
                | Err(Error::Missing | Error::Denied | Error::Expired | Error::Conflict) => (),
                Err(error) => return Err(error),
            }
        }
        if next.is_none() && rows.len() > 128 {
            // Continue from the inspected source-visible batch, even when
            // some proposals no longer produce any permitted association.
            next = Some(format!("{fingerprint}:{}", string(&rows[127], "key")?));
        }
        tx.commit()?;
        let response = reply(api::reply::Result::ContainerRecreationPage(
            api::ContainerRecreationPage {
                revision,
                candidates,
                next,
                ..Default::default()
            },
        ));
        if response.encoded_len() > MAX_REPLY_BYTES {
            return Err(Error::Limit);
        }
        Ok(response)
    }

    pub(in crate::disk::workspace) fn workspace_dismiss_container_recreation(
        &self,
        context: &Context,
        request: api::DismissContainerRecreation,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        candidate_ref(&request.candidate)?;
        let mut tx = self.begin()?;
        if working.expected != Some(number(&tx.root, "revision")?) {
            return Err(Error::Conflict);
        }
        let mut scope = working.clone();
        tx.selection(context, working, true)?;
        if let Some(focus) = scope.focus.take() {
            scope.roots = vec![focus];
        }
        let mut row = tx.get(&request.candidate)?.ok_or(Error::Expired)?;
        if !tx
            .project_recreation(context, &scope, &row, now, &mut None, None)?
            .is_some_and(|candidate| candidate.dismiss_allowed)
        {
            return Err(Error::Denied);
        }
        let parent = string(&row, "parent")?;
        row.remove("payload");
        row.remove("expires");
        row.remove("vtext");
        row.insert("action".into(), text("dismissed"));
        operations::strip_envelope(&mut row);
        // The small current dismissal basis outlives disposable review detail,
        // until superseded by the source or its inventory endpoint is removed.
        tx.put(&request.candidate, &parent, Class::Inventory, row)?;
        Ok(mutation(tx.commit()?, Vec::new()))
    }
}
