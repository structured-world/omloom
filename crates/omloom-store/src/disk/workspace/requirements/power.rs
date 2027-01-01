//! Selected accepted supply paths, read in the evaluator's existing transaction.
use super::*;
use crate::physical::power as graph;

#[cfg(test)]
mod tests;

pub(super) fn validate(
    condition: &api::PowerPathRequirement,
) -> Result<(Vec<AssetRef>, Vec<AssetRef>)> {
    if !(2..=graph::MAX_SOURCES).contains(&condition.sources.len())
        || condition.boundaries.len() > graph::MAX_SOURCES
    {
        return Err(Error::Invalid);
    }
    let parse = |values: &[wire::AssetRef]| {
        values
            .iter()
            .map(|v| parse_target(Some(v)))
            .collect::<Result<Vec<_>>>()
    };
    let sources = parse(&condition.sources)?;
    let boundaries = parse(&condition.boundaries)?;
    let unique: BTreeSet<_> = boundaries.iter().copied().collect();
    if unique.len() != boundaries.len() {
        return Err(Error::Invalid);
    }
    Ok((sources, boundaries))
}

/// One graph-work allowance for the entire selected requirement request.
pub(super) struct Budget {
    nodes: usize,
    edges: usize,
}
impl Budget {
    pub(super) fn new() -> Self {
        Self {
            nodes: graph::MAX_NODES,
            edges: graph::MAX_EDGES,
        }
    }
}

fn eligible(kind: i32) -> bool {
    matches!(
        wire::AssetKind::try_from(kind),
        Ok(wire::AssetKind::Device
            | wire::AssetKind::PhysicalComponent
            | wire::AssetKind::Port
            | wire::AssetKind::PowerFeed)
    )
}

fn power_name(row: &Properties, context: &Context, asset: AssetRef, kind: i32) -> Option<String> {
    if !context.field(asset, kind, "name", false) {
        return None;
    }
    // The trusted record API permits longer names than the workspace editor.
    // Bound the display projection without changing the stored name or identity.
    let name = row.get("name")?.as_str()?;
    const MAX_LABEL_BYTES: usize = 512;
    if name.len() <= MAX_LABEL_BYTES {
        return Some(name.to_owned());
    }
    Some(format!(
        "{}…",
        &name[..name.floor_char_boundary(MAX_LABEL_BYTES - '…'.len_utf8())]
    ))
}

struct RecordedGraph {
    nodes: Vec<AssetRef>,
    indices: BTreeMap<AssetRef, usize>,
    names: Vec<Option<String>>,
    roles: Vec<usize>,
    complete: [bool; graph::MAX_NODES],
    writable: [bool; graph::MAX_NODES],
    edges: Vec<(usize, usize)>,
    authorized: [bool; graph::MAX_NODES],
}
impl RecordedGraph {
    fn new(budget: &Budget) -> Self {
        Self {
            nodes: Vec::with_capacity(budget.nodes),
            indices: BTreeMap::new(),
            names: Vec::with_capacity(budget.nodes),
            roles: Vec::with_capacity(graph::MAX_SOURCES),
            complete: [false; graph::MAX_NODES],
            writable: [false; graph::MAX_NODES],
            edges: Vec::with_capacity(budget.edges),
            authorized: [false; graph::MAX_NODES],
        }
    }
    fn insert(&mut self, resource: AssetRef, budget: &mut Budget) -> Option<usize> {
        if let Some(&index) = self.indices.get(&resource) {
            return Some(index);
        }
        if budget.nodes == 0 {
            return None;
        }
        budget.nodes -= 1;
        let index = self.nodes.len();
        self.nodes.push(resource);
        self.names.push(None);
        self.indices.insert(resource, index);
        Some(index)
    }
    fn graph<'a>(&'a self, boundaries: &'a [usize]) -> graph::Graph<'a> {
        graph::Graph {
            complete: &self.complete[..self.nodes.len()],
            edges: &self.edges,
            sources: &self.roles,
            boundaries,
        }
    }
    fn resource(&self, index: usize) -> api::PowerPathResource {
        api::PowerPathResource {
            target: Some(target_wire(self.nodes[index])),
            name: self.names[index].clone(),
        }
    }
    fn project_path(&self, path: graph::WitnessPath) -> api::PowerPathWitness {
        api::PowerPathWitness {
            source: path.source as u32,
            nodes: path.nodes().map(|index| self.resource(index)).collect(),
        }
    }
    fn authorized_edges(&self) -> Vec<(usize, usize)> {
        self.edges
            .iter()
            .copied()
            .filter(|&(child, parent)| self.authorized[child] && self.authorized[parent])
            .collect()
    }
    fn sources_authorized(&self) -> bool {
        self.roles.iter().all(|&role| self.authorized[role])
    }
    fn visible_counterexample(
        &self,
        response: &mut api::RequirementResult,
    ) -> Result<Option<core::Decision>> {
        if !self.sources_authorized() {
            return Ok(None);
        }
        let edges = self.authorized_edges();
        let visible = graph::Graph {
            edges: &edges,
            ..self.graph(&[])
        };
        let assessment = visible.evaluate().map_err(|_| Error::Corrupt)?;
        if assessment.decision.state == core::State::Failed {
            return self.assessment(assessment, response).map(Some);
        }
        Ok(None)
    }
    fn explain(&self, subject: usize, response: &mut api::RequirementResult) -> Result<()> {
        // Never project a newly discovered endpoint before its authorization succeeds.
        if !self.sources_authorized() || !self.authorized[subject] {
            return Ok(());
        }
        let edges = self.authorized_edges();
        let authorized = graph::Graph {
            edges: &edges,
            ..self.graph(&[])
        };
        for path in authorized
            .witnesses(subject)
            .map_err(|_| Error::Corrupt)?
            .into_iter()
            .flatten()
        {
            response.power_paths.push(self.project_path(path));
        }
        Ok(())
    }
    fn unknown(
        &self,
        reason: core::Reason,
        response: &mut api::RequirementResult,
    ) -> Result<core::Decision> {
        // Only a previously permitted segment can be shown at an undisclosable or unfinished frontier.
        if let Some(index) = self
            .edges
            .iter()
            .find(|&&(child, parent)| self.authorized[child] && !self.authorized[parent])
            .map(|&(child, _)| child)
        {
            self.explain(index, response)?;
        }
        Ok(core::Decision::unknown(reason))
    }
    fn assessment(
        &self,
        assessment: graph::Assessment,
        response: &mut api::RequirementResult,
    ) -> Result<core::Decision> {
        if let Some(index) = assessment.subject {
            response.target = Some(target_wire(self.nodes[index]));
            response.field = Some("physical".into());
            response.field_writable = self.writable[index];
            if assessment.decision.reason == core::Reason::Missing {
                response
                    .resolutions
                    .push(api::RequirementResolution::ReviewSource as i32);
            }
            self.explain(index, response)?;
        }
        Ok(assessment.decision)
    }
}

impl Tx<'_> {
    fn power_upstream(&self, keys: Vec<Value>, limit: usize) -> Result<Vec<Properties>> {
        self.query("UNWIND $keys AS key MATCH (a:OmAsset {asset_id:key})-[:OmRelationFrom]->(r:OmRow) WHERE r.parent='relations' AND r.kind=$kind AND r.incarnation=a.incarnation RETURN {asset:r.asset,incarnation:r.incarnation,to_asset:r.to_asset,to_incarnation:r.to_incarnation} AS p LIMIT $limit", params([("keys",Value::Array(keys)),("kind",int(wire::RelationKind::PoweredBy as u64)?),("limit",int(limit as u64)?)]))
    }
    pub(in crate::disk::workspace) fn power_inputs(
        &self,
        context: &Context,
        anchor: AssetRef,
        kind: i32,
    ) -> Result<api::PowerInputChoices> {
        let mut choices = api::PowerInputChoices::default();
        if !context.field(anchor, kind, "relations", false)
            || !context.field(anchor, kind, "physical", false)
        {
            return Ok(choices);
        }
        let mut subjects = vec![text(asset_key(anchor))];
        let rack = kind == wire::AssetKind::Rack as i32;
        if rack {
            // A rack has no direct supply assertion. Offer inputs of explicitly installed devices, without inferring an A/B pair.
            subjects.clear();
            let installed = self.query("MATCH (a:OmAsset {asset_id:$rack})<-[:OmRelationTo]-(r:OmRow)<-[:OmRelationFrom]-(d:OmAsset) WHERE r.parent='relations' AND r.kind=$kind AND r.to_incarnation=a.incarnation AND r.incarnation=d.incarnation RETURN {asset_id:d.asset_id,incarnation:d.incarnation,kind:d.kind,adoption:d.adoption} AS p LIMIT 64", params([("rack",text(asset_key(anchor))),("kind",int(wire::RelationKind::InstalledIn as u64)?)]))?;
            for row in installed {
                let asset = stored::resource(&row)?;
                let kind = number(&row, "kind")? as i32;
                if eligible(kind)
                    && number(&row, "adoption")? == wire::Adoption::Adopted as u64
                    && context.readable(asset, kind)
                    && context.field(asset, kind, "relations", false)
                    && context.field(asset, kind, "physical", false)
                {
                    subjects.push(text(asset_key(asset)));
                }
            }
        } else if eligible(kind) {
            let key = format!("physical/{}", network::identity(anchor));
            choices.complete = self
                .get(&key)?
                .is_some_and(|row| matches!(row.get("approved"), Some(Value::Bool(true))));
        } else {
            return Ok(choices);
        }
        let target_limit = graph::MAX_NODES - subjects.len() - usize::from(rack);
        let edge_limit = if rack {
            graph::MAX_EDGES - 64
        } else {
            graph::MAX_EDGES
        };
        let mut targets = BTreeSet::new();
        let rows = self.power_upstream(subjects, edge_limit + 1)?;
        if rows.len() > edge_limit {
            choices.complete = false;
        }
        for row in rows.into_iter().take(edge_limit) {
            if targets.len() == target_limit {
                choices.complete = false;
                break;
            }
            targets.insert(upstream_target(&row)?);
        }
        if targets.len() > graph::MAX_SOURCES {
            choices.complete = false;
        }
        let keys = targets
            .iter()
            .map(|&target| text(asset_key(target)))
            .collect();
        let rows = self.query("UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN {asset_id:n.asset_id,incarnation:n.incarnation,kind:n.kind,adoption:n.adoption,name:n.name} AS p LIMIT 128", params([("keys",Value::Array(keys))]))?;
        for row in rows {
            let asset = stored::resource(&row)?;
            let kind = number(&row, "kind")? as i32;
            if !targets.contains(&asset)
                || !eligible(kind)
                || number(&row, "adoption")? != wire::Adoption::Adopted as u64
                || !context.readable(asset, kind)
                || !context.field(asset, kind, "physical", false)
                || !context.field(asset, kind, "relations", false)
            {
                continue;
            }
            if choices.inputs.len() == graph::MAX_SOURCES {
                break;
            }
            let name = power_name(&row, context, asset, kind);
            choices.inputs.push(api::PowerPathResource {
                target: Some(target_wire(asset)),
                name,
            });
        }
        choices.complete &= choices.inputs.len() == targets.len();
        Ok(choices)
    }
    pub(super) fn requirement_power_paths(
        &self,
        context: &Context,
        condition: &api::PowerPathRequirement,
        budget: &mut Budget,
        response: &mut api::RequirementResult,
    ) -> Result<core::Decision> {
        let (sources, boundaries) = validate(condition)?;
        let mut recorded = RecordedGraph::new(budget);
        for source in sources {
            let Some(index) = recorded.insert(source, budget) else {
                return recorded.unknown(core::Reason::Incomplete, response);
            };
            recorded.roles.push(index);
        }
        let mut start = 0;
        let mut cut_boundary = None;
        while start < recorded.nodes.len() {
            let end = recorded.nodes.len();
            let width = end - start;
            let keys = recorded.nodes[start..end]
                .iter()
                .map(|&n| text(asset_key(n)))
                .collect();
            let rows = self.query(
                "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN {asset_id:n.asset_id,incarnation:n.incarnation,kind:n.kind,adoption:n.adoption,name:n.name} AS p LIMIT 128",
                params([("keys", Value::Array(keys))]),
            )?;
            let mut restricted = rows.len() != width;
            let mut unsupported = false;
            let mut seen = [false; graph::MAX_NODES];
            for row in rows {
                let asset = stored::resource(&row)?;
                let Some(&index) = recorded.indices.get(&asset) else {
                    restricted = true;
                    continue;
                };
                if index < start || index >= end || seen[index] {
                    restricted = true;
                    continue;
                }
                seen[index] = true;
                let kind = i32::try_from(number(&row, "kind")?).map_err(|_| Error::Corrupt)?;
                if !context.readable(asset, kind)
                    || !context.field(asset, kind, "physical", false)
                    || !context.field(asset, kind, "relations", false)
                    || number(&row, "adoption")? != wire::Adoption::Adopted as u64
                {
                    restricted = true;
                    continue;
                }
                if !eligible(kind) {
                    unsupported = true;
                    continue;
                }
                recorded.names[index] = power_name(&row, context, asset, kind);
                recorded.writable[index] = context.field(asset, kind, "physical", true);
                recorded.authorized[index] = true;
            }
            restricted |= seen[start..end].iter().any(|&present| !present);
            if restricted || unsupported {
                // A proof entirely inside the permitted graph remains valid even when another branch is hidden.
                if cut_boundary.is_none()
                    && let Some(decision) = recorded.visible_counterexample(response)?
                {
                    return Ok(decision);
                }
                return recorded.unknown(
                    if restricted {
                        core::Reason::Restricted
                    } else {
                        core::Reason::Unsupported
                    },
                    response,
                );
            }
            // A terminal boundary may not conceal known upstream equipment.
            // Authorize its direct targets, then stop without traversing further.
            if let Some(index) = cut_boundary {
                return recorded.assessment(
                    graph::Assessment {
                        decision: core::Decision::unknown(core::Reason::ScopeMismatch),
                        subject: Some(index),
                    },
                    response,
                );
            }
            let terminals: Vec<_> = boundaries
                .iter()
                .filter_map(|b| recorded.indices.get(b).copied())
                .collect();
            // All nodes through end, including newly discovered parents, are authorized above.
            // A visible counterexample needs no traversal of its private upstream network.
            let partial = recorded
                .graph(&terminals)
                .evaluate()
                .map_err(|_| Error::Corrupt)?;
            if partial.decision.state == core::State::Failed {
                return recorded.assessment(partial, response);
            }
            let keys = recorded.nodes[start..end]
                .iter()
                .map(|&n| text(format!("physical/{}", network::identity(n))))
                .collect();
            for row in self.query(
                "UNWIND $keys AS key MATCH (n:OmRow {key:key}) RETURN {asset:n.asset,incarnation:n.incarnation,approved:n.approved} AS p LIMIT 128",
                params([("keys", Value::Array(keys))]),
            )? {
                let asset = target(&row)?;
                let &index = recorded.indices.get(&asset).ok_or(Error::Corrupt)?;
                recorded.complete[index] = match row.get("approved") {
                    None | Some(Value::Null) => false,
                    Some(Value::Bool(v)) => *v,
                    _ => return Err(Error::Corrupt),
                };
            }
            let keys = recorded.nodes[start..end]
                .iter()
                .map(|&n| text(asset_key(n)))
                .collect();
            // The one-row sentinel also verifies that a terminal has no upstream
            // edge when the accepted graph has used its full edge allowance.
            let mut rows = self.power_upstream(keys, budget.edges + 1)?;
            if rows.len() > budget.edges {
                budget.edges = 0;
                return Ok(core::Decision::unknown(core::Reason::Incomplete));
            }
            budget.edges -= rows.len();
            rows.sort_by(|a, b| {
                let compare = |field: &str| {
                    a.get(field)
                        .and_then(Value::as_str)
                        .cmp(&b.get(field).and_then(Value::as_str))
                };
                compare("asset")
                    .then_with(|| compare("incarnation"))
                    .then_with(|| compare("to_asset"))
                    .then_with(|| compare("to_incarnation"))
            });
            for row in rows {
                let from = target(&row)?;
                let to = upstream_target(&row)?;
                let &child = recorded.indices.get(&from).ok_or(Error::Corrupt)?;
                if boundaries.contains(&from) {
                    cut_boundary = Some(child);
                }
                let Some(parent) = recorded.insert(to, budget) else {
                    recorded.explain(child, response)?;
                    return Ok(core::Decision::unknown(core::Reason::Incomplete));
                };
                recorded.edges.push((child, parent));
            }
            start = end;
        }
        if let Some(index) = cut_boundary {
            return recorded.assessment(
                graph::Assessment {
                    decision: core::Decision::unknown(core::Reason::ScopeMismatch),
                    subject: Some(index),
                },
                response,
            );
        }
        let terminals: Vec<_> = boundaries
            .iter()
            .filter_map(|b| recorded.indices.get(b).copied())
            .collect();
        let assessment = recorded
            .graph(&terminals)
            .evaluate()
            .map_err(|_| Error::Corrupt)?;
        if assessment.decision.state == core::State::Satisfied {
            for &terminal in &terminals {
                for path in recorded
                    .graph(&terminals)
                    .witnesses(terminal)
                    .map_err(|_| Error::Corrupt)?
                    .into_iter()
                    .flatten()
                {
                    if !response
                        .power_paths
                        .iter()
                        .any(|previous| previous.source == path.source as u32)
                    {
                        response.power_paths.push(recorded.project_path(path));
                    }
                }
            }
            response.power_paths.sort_by_key(|path| path.source);
        }
        recorded.assessment(assessment, response)
    }
}
fn upstream_target(row: &Properties) -> Result<AssetRef> {
    Ok(AssetRef {
        asset: string(row, "to_asset")?
            .parse()
            .map_err(|_| Error::Corrupt)?,
        incarnation: string(row, "to_incarnation")?
            .parse()
            .map_err(|_| Error::Corrupt)?,
    })
}
