//! Descriptive probes index existing current fields, never a machine fingerprint.
//! Comparison has no writes or automatic identity/adoption decision.
use super::*;
use core::fmt;

struct ObservedValue<'a>(Option<&'a field::Value>);

impl fmt::Display for ObservedValue<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(field::Value::Text(value)) => f.write_str(value),
            Some(field::Value::Integer(value)) => fmt::Display::fmt(value, f),
            Some(field::Value::Flag(value)) => fmt::Display::fmt(value, f),
            Some(field::Value::Clear(_)) => f.write_str("an explicitly unknown value"),
            Some(field::Value::Equipment(_)) => {
                f.write_str("structured equipment evidence (not an exact comparable value)")
            }
            None => f.write_str("an unavailable value"),
        }
    }
}

pub(in crate::disk) const DESCRIPTORS: &[&str] = &[
    "name",
    "model",
    "manufacturer",
    "serial",
    "cpu_model",
    "logical_cpus",
    "visible_memory_bytes",
    "installation_kind",
    "interface_kind",
];

pub(in crate::disk) fn subject_kind(kind: i32) -> bool {
    matches!(
        wire::AssetKind::try_from(kind),
        Ok(wire::AssetKind::Device
            | wire::AssetKind::VirtualMachine
            | wire::AssetKind::SoftwareInstallation
            | wire::AssetKind::Interface)
    )
}

pub(in crate::disk) fn descriptor(field: &wire::Field) -> Option<String> {
    if !DESCRIPTORS.contains(&field.name.as_str()) {
        return None;
    }
    let mut digest = Sha256::new();
    match &field.value {
        Some(field::Value::Text(value)) if !value.trim().is_empty() => {
            digest.update([1]);
            digest.update(value.as_bytes());
        }
        Some(field::Value::Integer(value)) if *value > 0 => {
            digest.update([2]);
            digest.update(value.to_be_bytes());
        }
        _ => return None,
    }
    Some(format!(
        "descriptor/{}/{:x}",
        field.name,
        base16ct::HexDisplay(&digest.finalize())
    ))
}

/// Indexed ways to reach the resources `a` that a finding may describe, and the clauses
/// that give such a resource its `priority` among them: 1 for a reported identifier, 2 for a described value, 3 for
/// the name alone, 0 when nothing the caller may read agrees.
fn candidate_probes(
    context: &Context,
    kinds: &[i32],
    identifiers: Vec<Value>,
    descriptors: &[(&wire::Field, String)],
    values: &mut HashMap<String, Value>,
) -> Result<(Vec<String>, String)> {
    let mut entries = Vec::new();
    let mut ranks = [const { Vec::new() }; 3];
    if !identifiers.is_empty() {
        values.insert("identifiers".into(), Value::Array(identifiers));
        let visible = assets::visible_clause_for(context, Some(FIELD), values, "a");
        entries.push(
            "UNWIND $identifiers AS claim MATCH (n:OmRow {claim:claim}) MATCH (a:OmAsset {asset_id:n.asset})"
                .to_owned(),
        );
        ranks[0].push(format!("({visible} AND EXISTS {{ MATCH (i:OmRow {{parent:a.asset_id+'/'+a.incarnation+'/identity-evidence'}}) WHERE i.claim IN $identifiers }})"));
    }
    if !descriptors.is_empty() {
        entries.push(
            "UNWIND $descriptors AS descriptor MATCH (n:OmSourceClaim {descriptor:descriptor}) MATCH (a:OmAsset {asset_id:n.asset_id})"
                .to_owned(),
        );
    }
    for (index, (field, probe)) in descriptors.iter().enumerate() {
        let name = field.name.as_str();
        let visible = assets::visible_clause_for(context, Some(name), values, "a");
        values.insert(format!("probe{index}"), text(probe));
        let mut reported = format!(
            "EXISTS {{ MATCH (o:OmSourceClaim {{asset_id:a.asset_id}}) WHERE o.descriptor=$probe{index} }}"
        );
        let mut labels = resource::candidate_labels(kinds, name).peekable();
        if labels.peek().is_some() {
            let accepted = resource::built_in(name).ok_or(Error::Corrupt)?;
            let condition = accepted.condition("a", field, |value| {
                values.insert(format!("accepted{index}"), value);
                format!("$accepted{index}")
            })?;
            reported = format!("(({condition}) OR {reported})");
            entries.extend(
                labels.map(|label| format!("MATCH (a:{label} {{{name}:$accepted{index}}})")),
            );
        }
        ranks[if name == "name" { 2 } else { 1 }].push(format!("({visible} AND {reported})"));
    }
    values.insert(
        "descriptors".into(),
        Value::Array(descriptors.iter().map(|(_, probe)| text(probe)).collect()),
    );
    // The conditions are projected first: the engine answers `EXISTS` with false when it
    // stands inside `CASE WHEN`.
    let mut agreed = Vec::new();
    let mut cases = Vec::new();
    for (conditions, rank) in ranks.iter().zip(1..) {
        if !conditions.is_empty() {
            agreed.push(format!("({}) AS agreed{rank}", conditions.join(" OR ")));
            cases.push(format!("WHEN agreed{rank} THEN {rank}"));
        }
    }
    Ok((
        entries,
        format!(
            "WITH a, {} WITH a, CASE {} ELSE 0 END AS priority",
            agreed.join(", "),
            cases.join(" ")
        ),
    ))
}

impl Store {
    pub(super) fn workspace_descriptive_candidates(
        &self,
        context: &Context,
        mut request: api::FindIdentityCandidates,
        working: &api::WorkingContext,
    ) -> Result<api::Reply> {
        if request.target.is_some() || !request.claims.is_empty() {
            return Err(Error::Invalid);
        }
        let finding = request.finding.as_ref().ok_or(Error::Invalid)?;
        validate(finding)?;
        if finding.fields.len() > MAX_FIELDS
            || finding.addresses.len() > 64
            || finding.key.len() > 256
        {
            return Err(Error::Limit);
        }
        let kind =
            if finding.kind == wire::AssetKind::Unspecified as i32 && finding.key == "hardware" {
                request.kind
            } else {
                if request.kind != 0 {
                    return Err(Error::Invalid);
                }
                finding.kind
            };
        let unclassified = finding.kind == wire::AssetKind::Unspecified as i32
            && finding.key == "hardware"
            && kind == 0;
        if !unclassified
            && !matches!(
                wire::AssetKind::try_from(kind),
                Ok(wire::AssetKind::Device
                    | wire::AssetKind::VirtualMachine
                    | wire::AssetKind::SoftwareInstallation
                    | wire::AssetKind::Interface)
            )
        {
            return Err(Error::Invalid);
        }
        let tx = self.begin()?;
        let selection = tx.selection(context, working, false)?;
        let mut fields = BTreeSet::new();
        for field in &finding.fields {
            if !fields.insert(field.name.as_str()) {
                return Err(Error::Invalid);
            }
            tx.validate_field(
                if unclassified {
                    wire::AssetKind::Device as i32
                } else {
                    kind
                },
                field,
            )?;
        }
        let cursor = request.cursor.take();
        let mut hash = Sha256::new();
        hash.update(request.encode_to_vec());
        hash.update(assets::query_fingerprint(
            &api::Query {
                roots: working.roots.clone(),
                focus: working.focus.clone(),
                ..Default::default()
            },
            context,
        ));
        let fingerprint = base16ct::lower::encode_string(&hash.finalize());
        let revision = number(&tx.root, "revision")?;
        let after = match &cursor {
            Some(cursor) => {
                assets::page_position(cursor, revision, &fingerprint, context.authority_revision)?
            }
            None => "",
        };
        let (priority, key) = if after.is_empty() {
            (0, "")
        } else {
            let (priority, key) = after.split_once(',').ok_or(Error::Invalid)?;
            (priority.parse::<u64>().map_err(|_| Error::Invalid)?, key)
        };
        let identifiers: Vec<_> = finding
            .identity
            .iter()
            .filter(|claim| claim.quality != api::HostIdentityQuality::Unreliable as i32)
            .map(|claim| text(lookup(claim)))
            .collect();
        let descriptors: Vec<_> = finding
            .fields
            .iter()
            .filter_map(|field| Some((field, descriptor(field)?)))
            .collect();
        if identifiers.is_empty() && descriptors.is_empty() {
            return Ok(reply(api::reply::Result::IdentityCandidates(
                api::IdentityCandidates {
                    revision,
                    ..Default::default()
                },
            )));
        }
        let kinds = if unclassified {
            vec![
                wire::AssetKind::Device as i32,
                wire::AssetKind::VirtualMachine as i32,
            ]
        } else {
            vec![kind]
        };
        let mut values = HashMap::from([
            (
                "kinds".into(),
                Value::Array(
                    kinds
                        .iter()
                        .map(|kind| Value::Int((*kind).into()))
                        .collect(),
                ),
            ),
            ("priority".into(), int(priority)?),
            ("after".into(), text(key)),
        ]);
        let readable = assets::visible_clause_for(context, None, &mut values, "a");
        let (entries, ranking) =
            candidate_probes(context, &kinds, identifiers, &descriptors, &mut values)?;
        let members = if let Some(focus) = selection.focus {
            let mut members = BTreeSet::from([focus]);
            members.extend(tx.local_children(context, focus)?);
            Some(members)
        } else {
            None
        };
        let scope = if let Some(members) = members {
            values.insert(
                "members".into(),
                Value::Array(members.into_iter().map(|v| text(asset_key(v))).collect()),
            );
            "a.asset_id IN $members"
        } else {
            "true"
        };
        let rooted = selection.focus.is_none() && !working.roots.is_empty();
        let limit = if rooted { MAX_BULK + 1 } else { 26 };
        values.insert("batch".into(), int(limit as u64)?);
        // Every entry ranks a resource by all of its permitted evidence, so the pages
        // merged from them agree about its place. Rooted membership is then proved from
        // the candidates upward, not by expanding the entire selected estate.
        let queries: Vec<_> = entries
            .iter()
            .map(|entry| {
                format!(
                    "{entry} WHERE a.kind IN $kinds AND a.adoption={} AND {readable} AND {scope} WITH DISTINCT a {ranking} WHERE priority>0 AND (priority>$priority OR (priority=$priority AND a.asset_id>$after)) RETURN {{asset_id:a.asset_id, incarnation:a.incarnation, kind:a.kind, revision:a.revision, priority:priority}} AS p ORDER BY p.priority,p.asset_id LIMIT $batch",
                    wire::Adoption::Adopted as i32
                )
            })
            .collect();
        let mut rows = Vec::with_capacity(26);
        let mut examined = 0;
        loop {
            let mut merged = BTreeMap::new();
            for query in &queries {
                for row in tx.query(query, Some(values.clone()))? {
                    merged.insert((number(&row, "priority")?, string(&row, "asset_id")?), row);
                }
            }
            let batch: Vec<_> = merged.into_values().take(limit).collect();
            if !rooted {
                rows = batch;
                break;
            }
            let targets = batch
                .iter()
                .take(MAX_BULK)
                .map(stored::resource)
                .collect::<Result<Vec<_>>>()?;
            let allowed = tx.owned_focuses(context, &working.roots, &targets)?;
            examined += targets.len();
            for (row, target) in batch.iter().take(MAX_BULK).zip(targets) {
                if allowed.contains(&target) {
                    rows.push(row.clone());
                    if rows.len() == 26 {
                        break;
                    }
                }
            }
            if rows.len() == 26 || batch.len() <= MAX_BULK {
                break;
            }
            if examined == 1024 {
                return Err(Error::Limit);
            }
            let last = &batch[MAX_BULK - 1];
            values.insert("priority".into(), int(number(last, "priority")?)?);
            values.insert("after".into(), text(string(last, "asset_id")?));
        }
        let more = rows.len() > 25;
        let mut subjects = Vec::with_capacity(25);
        let mut shown = Vec::with_capacity(25);
        for row in rows.iter().take(25) {
            let target = stored::resource(row)?;
            shown.push(text(asset_key(target)));
            subjects.push(Value::Map(props([
                ("parent", text(parent(target))),
                ("asset", text(asset_key(target))),
            ])));
        }
        let resources = tx
            .query(
                "UNWIND $keys AS key MATCH (a:OmAsset {asset_id:key}) RETURN properties(a) AS p",
                params([("keys", Value::Array(shown.clone()))]),
            )?
            .into_iter()
            .map(|row| Ok((stored::resource(&row)?, row)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut values = HashMap::from([("subjects".into(), Value::Array(subjects))]);
        let allowed = assets::visible_clause_for(context, Some(FIELD), &mut values, "a");
        let identities = tx.query(
            &format!("UNWIND $subjects AS subject MATCH (n:OmRow {{parent:subject.parent}}) MATCH (a:OmAsset {{asset_id:subject.asset}}) WHERE {allowed} RETURN properties(n) AS p LIMIT {}", MAX_CHILDREN + 1),
            Some(values),
        )?;
        let mut values = HashMap::from([("keys".into(), Value::Array(shown))]);
        let allowed_fields = DESCRIPTORS
            .iter()
            .map(|field| {
                let allowed = assets::visible_clause_for(context, Some(field), &mut values, "a");
                format!("(n.field='{field}' AND {allowed})")
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        let claims = tx.query(
            &format!("UNWIND $keys AS key MATCH (n:OmSourceClaim {{asset_id:key}}) MATCH (a:OmAsset {{asset_id:key}}) WHERE {allowed_fields} RETURN properties(n) AS p LIMIT {}", MAX_CHILDREN + 1),
            Some(values),
        )?;
        if identities.len() + claims.len() > MAX_CHILDREN {
            return Err(Error::Limit);
        }
        let mut items = Vec::with_capacity(rows.len().min(25));
        let mut explanations = Vec::with_capacity(rows.len().min(25));
        let mut position = String::new();
        for row in rows.iter().take(25) {
            let target = stored::resource(row)?;
            let kind = number(row, "kind")? as i32;
            let asset = asset_key(target);
            let identity_parent = parent(target);
            let accepted =
                resource::accepted_values(resources.get(&target).ok_or(Error::Corrupt)?, |name| {
                    DESCRIPTORS.contains(&name) && context.field(target, kind, name, false)
                })?;
            let item = api::Item {
                target: Some(target_wire(target)),
                kind,
                revision: number(row, "revision")?,
                fields: accepted
                    .into_iter()
                    .filter_map(|accepted| accepted.field)
                    .collect(),
            };
            let mut identity = Vec::with_capacity(MAX_CLAIMS * current_facts::MAX_SOURCES);
            let mut observations = Vec::new();
            if context.field(target, kind, FIELD, false) {
                for fact in &identities {
                    if fact.get("parent").and_then(Value::as_str) == Some(&identity_parent) {
                        identity.push(
                            api::HostIdentityClaim::decode(binary(fact, "payload")?)
                                .map_err(|_| Error::Corrupt)?,
                        );
                    }
                }
            }
            for claim in &claims {
                if claim.get(stored::ASSET_ID.name).and_then(Value::as_str) == Some(&asset)
                    && context.field(target, kind, &string(claim, value::FIELD.name)?, false)
                {
                    observations.push((value::read(claim)?, string(claim, "source")?));
                }
            }
            let mut explanation = api::IdentityCandidateExplanation::default();
            for claim in &finding.identity {
                let same_namespace = identity
                    .iter()
                    .filter(|v| v.kind == claim.kind && v.namespace == claim.namespace)
                    .collect::<Vec<_>>();
                if same_namespace.is_empty() {
                    explanation.unknowns.push(format!(
                        "{}: no permitted same-layer identifier",
                        claim.namespace
                    ));
                } else {
                    if same_namespace.iter().any(|v| v.digest == claim.digest) {
                        explanation.matches.push(format!(
                            "{}: equal reported identifier; cloning or movement remains possible",
                            claim.namespace
                        ));
                    }
                    if same_namespace.iter().any(|v| v.digest != claim.digest) {
                        explanation.conflicts.push(format!(
                            "{}: different reported identifier",
                            claim.namespace
                        ));
                    }
                }
            }
            if finding.identity.is_empty() {
                explanation
                    .unknowns
                    .push("No permanent subject identifier in this finding".into());
            }
            for proposed in &finding.fields {
                if !DESCRIPTORS.contains(&proposed.name.as_str()) {
                    continue;
                }
                if !context.field(target, kind, &proposed.name, false) {
                    continue;
                }
                for (observed, source) in &observations {
                    if observed.name != proposed.name {
                        continue;
                    }
                    let message = format!(
                        "{}: source {} reports {}; inspect its collection window before assuming continuity",
                        observed.name,
                        source,
                        ObservedValue(observed.value.as_ref())
                    );
                    if descriptor(proposed).is_none() || descriptor(observed).is_none() {
                        explanation.unknowns.push(message);
                    } else if descriptor(proposed) == descriptor(observed) {
                        explanation.matches.push(message);
                    } else {
                        explanation.conflicts.push(message);
                    }
                }
                if let Some(accepted) = item.fields.iter().find(|v| v.name == proposed.name) {
                    if descriptor(proposed).is_none() || descriptor(accepted).is_none() {
                        explanation.unknowns.push(format!(
                            "{}: current evidence is not an exact comparable value",
                            proposed.name
                        ));
                    } else if descriptor(proposed) == descriptor(accepted) {
                        explanation.matches.push(format!(
                            "{}: same current declared value, not identity proof",
                            proposed.name
                        ));
                    } else {
                        explanation.conflicts.push(format!("{}: different declared value; replacement, upgrade or reinstall may explain it", proposed.name));
                    }
                } else {
                    explanation
                        .unknowns
                        .push(format!("{}: no current declared value", proposed.name));
                }
            }
            position = format!("{},{}", number(row, "priority")?, asset);
            items.push(item);
            explanations.push(explanation);
        }
        let response = reply(api::reply::Result::IdentityCandidates(
            api::IdentityCandidates {
                items,
                explanations,
                revision,
                next: more.then(|| {
                    format!(
                        "{revision}:{fingerprint}:{}:{position}",
                        context.authority_revision
                    )
                }),
            },
        ));
        if response.encoded_len() > MAX_REPLY_BYTES {
            return Err(Error::Limit);
        }
        Ok(response)
    }
}
