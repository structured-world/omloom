use super::{
    evidence::{Evidence, Layer},
    link::Link,
    *,
};
use omloom_contracts::ids::RelationId;
use prost::Message;

#[derive(Clone, Copy)]
enum RelationEdit<'a> {
    Ordinary,
    /// Placement of a resource created in this transaction that owns nothing yet,
    /// so it cannot close a cycle. Its physical parent, if any, is its first.
    Created,
    Record,
    /// Taken down in this transaction; this is how it stood.
    Rebound(&'a Link),
    RetainingEnd(&'a str),
    Physical {
        plan: &'a str,
        actual: bool,
    },
}

pub(super) fn prefix_fact_matches(fact: &Properties, prefix: &Properties) -> Result<()> {
    let block: ipnet::IpNet = string(prefix, "cidr")?
        .parse()
        .map_err(|_| Error::Corrupt)?;
    let address: std::net::IpAddr = string(fact, "address")?
        .parse()
        .map_err(|_| Error::Corrupt)?;
    if !block.contains(&address) {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub(super) fn prefix_allocation_matches(
    allocation: &Properties,
    prefix: &Properties,
    address: std::net::IpAddr,
) -> Result<()> {
    if allocation.get("address_space") != prefix.get("address_space")
        || (match address {
            std::net::IpAddr::V4(ip) => ip.is_link_local(),
            std::net::IpAddr::V6(ip) => ip.is_unicast_link_local(),
        } && allocation.get("link_scope") != prefix.get("link_scope"))
    {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub(super) fn field_props(field: &wire::Field) -> Result<Properties> {
    let (kind, name, value) = match field.value.as_ref().ok_or(Error::Invalid)? {
        field::Value::Text(v) => (1, "vtext", text(v)),
        field::Value::Integer(v) => (2, "vint", Value::Int(*v)),
        field::Value::Flag(v) => (3, "vflag", Value::Bool(*v)),
        field::Value::Clear(_) => (4, "vtext", Value::Null),
        field::Value::Equipment(v) => (
            5,
            "payload",
            Value::Binary(omloom_contracts::equipment::encode(v).map_err(|_| Error::Invalid)?),
        ),
    };
    Ok(props([
        ("field", text(&field.name)),
        ("vtype", Value::Int(kind)),
        (name, value),
    ]))
}

pub(super) fn read_field(p: &Properties) -> Result<wire::Field> {
    let value = match number(p, "vtype")? {
        1 => field::Value::Text(string(p, "vtext")?),
        2 => field::Value::Integer(
            p.get("vint")
                .and_then(Value::as_int)
                .ok_or(Error::Corrupt)?,
        ),
        3 => field::Value::Flag(
            p.get("vflag")
                .and_then(Value::as_bool)
                .ok_or(Error::Corrupt)?,
        ),
        4 => field::Value::Clear(0),
        5 => {
            let bytes = p
                .get("payload")
                .and_then(|v| {
                    if let Value::Binary(b) = v {
                        Some(b.as_slice())
                    } else {
                        None
                    }
                })
                .ok_or(Error::Corrupt)?;
            omloom_contracts::equipment::check_encoded(bytes).map_err(|_| Error::Corrupt)?;
            let value = wire::EquipmentClaim::decode(bytes).map_err(|_| Error::Corrupt)?;
            omloom_contracts::equipment::validate_field(
                p.get("field")
                    .and_then(Value::as_str)
                    .ok_or(Error::Corrupt)?,
                &value,
            )
            .map_err(|_| Error::Corrupt)?;
            field::Value::Equipment(value)
        }
        _ => return Err(Error::Corrupt),
    };
    Ok(wire::Field {
        name: string(p, "field")?,
        value: Some(value),
    })
}

/// A resource as its callers see it: `custom` are its accepted values of defined
/// fields, `evidence` what sources say about it. The source objects it was
/// adopted from are left to the caller that shows them.
pub(super) fn asset_projection(
    target: AssetRef,
    root: &Properties,
    custom: &[Properties],
    evidence: &Evidence,
    include: impl Fn(&str) -> bool,
) -> Result<wire::Asset> {
    Ok(wire::Asset {
        target: Some(wire::AssetRef {
            asset_id: target.asset.to_string(),
            incarnation: target.incarnation.to_string(),
        }),
        kind: number(root, "kind")? as i32,
        adoption: number(root, "adoption")? as i32,
        revision: number(root, "revision")?,
        intended: custom::accepted(root, custom, &include)?,
        imported: evidence.observations(Layer::Imported, &include)?,
        observed: evidence.observations(Layer::Observed, &include)?,
        ..Default::default()
    })
}

impl Store {
    /// Full accepted intent replacement and partial evidence updates. `expected`
    /// is the accepted inventory revision, never an observation timestamp.
    pub fn save_asset(
        &self,
        record: &Record,
        expected: Option<u64>,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        self.save_asset_inner(record, expected, None, actor, now)
    }
    /// Evidence refresh binds both accepted intent and the projection used to
    /// prepare it. Opaque provider revisions cannot be ordered by their text.
    pub fn refresh_asset(
        &self,
        record: &Record,
        expected: u64,
        projection: u64,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        self.save_asset_inner(record, Some(expected), Some(projection), actor, now)
    }
    fn save_asset_inner(
        &self,
        record: &Record,
        expected: Option<u64>,
        projection: Option<u64>,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        let Some(record::Body::Asset(asset)) = &record.wire().body else {
            return Err(Error::Invalid);
        };
        let target = AssetRef::try_from(asset.target.as_ref().ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
        bounded(actor)?;
        int(now)?;
        let key = asset_key(target);
        let mut tx = self.begin()?;
        if tx.get(&format!("removed/{}", target.asset))?.is_some() {
            return Err(Error::Conflict);
        }
        if tx.root.get("restored") == Some(&Value::Bool(true)) {
            return Err(Error::RecoveryRequired);
        }
        if projection.is_some_and(|r| number(&tx.root, "revision").ok() != Some(r)) {
            return Err(Error::Conflict);
        }
        let old = tx.resource(target.asset)?;
        match (&old, expected) {
            (None, None) => {}
            (Some(p), Some(rev))
                if number(p, "revision")? == rev && stored::resource(p)? == target => {}
            _ => return Err(Error::Conflict),
        }
        if asset.kind == wire::AssetKind::PhysicalPosition as i32 {
            let prior = old.as_ref().ok_or(Error::Invalid)?;
            if number(prior, "kind")? != wire::AssetKind::PhysicalPosition as u64 {
                return Err(Error::Invalid);
            }
        }
        if asset.kind != wire::AssetKind::Container as i32
            && old.as_ref().is_some_and(|p| {
                p.get("kind").and_then(Value::as_int) == Some(wire::AssetKind::Container as i64)
            })
        {
            return Err(Error::Conflict);
        }
        if old
            .as_ref()
            .is_some_and(|p| p.get("kind").and_then(Value::as_int) != Some(i64::from(asset.kind)))
            || asset.adoption == wire::Adoption::Archived as i32
        {
            // Retained allocations and relations require explicit release before
            // archival or retyping; hidden endpoints would strand those records.
            tx.require_no_ipam_state(target)?;
            tx.require_no_account_references(target)?;
            if tx
                .children(&key)?
                .iter()
                .any(|row| row.contains_key("link_kind"))
            {
                return Err(Error::Conflict);
            }
            let attached = tx.query(
                &format!(
                    "MATCH (a:OmAsset {{asset_id:$asset}})-[r:{}]-(other:OmAsset) RETURN {{}} AS p LIMIT 1",
                    link::edges(&link::KINDS)
                ),
                params([("asset", text(target.asset.to_string()))]),
            )?;
            if !attached.is_empty() {
                return Err(Error::Conflict);
            }
        }
        if asset.adoption == wire::Adoption::Archived as i32 {
            let old = old.as_ref().ok_or(Error::Invalid)?;
            if tx.has_open_operation(&target.asset.to_string(), None)? {
                return Err(Error::Conflict);
            }
            if number(old, "adoption")? == wire::Adoption::Archived as u64 {
                tx.commit()?;
                return number(old, "revision");
            }
            tx.retire_current_facts(target)?;
            tx.retire_evidence(target.asset)?;
            tx.retire_responsibility(target)?;
            tx.remove(&workspace::CONTAINER_RUNTIME, &key)?;
            for row in tx.children(&key)? {
                tx.delete(&string(&row, "key")?)?;
            }
            let revision = number(old, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?;
            let mut row = stored::resource_props(target);
            row.extend(props([
                ("kind", Value::Int(asset.kind.into())),
                ("adoption", int(wire::Adoption::Archived as u64)?),
                ("revision", int(revision)?),
            ]));
            tx.withdraw_fields(target, &mut row, |_| false)?;
            tx.save_resource(target, row, Some(old))?;
            tx.audit(&key, actor, "inventory.archived", revision, now)?;
            tx.commit()?;
            return Ok(revision);
        }
        if old.as_ref().is_some_and(|p| {
            p.get("adoption") == Some(&Value::Int(wire::Adoption::Archived as i64))
        }) {
            return Err(Error::Conflict);
        }
        let known = tx.evidence(target.asset)?;
        known.admit(asset)?;
        tx.validate_full_asset_fields(target, asset)?;
        let kind_changed = old
            .as_ref()
            .is_some_and(|p| p.get("kind") != Some(&Value::Int(asset.kind.into())));
        let mut intent_changed = old.as_ref().is_none_or(|p| {
            p.get("kind") != Some(&Value::Int(asset.kind.into()))
                || p.get("adoption") != Some(&Value::Int(asset.adoption.into()))
        });
        // Another kind holds other values, so its record starts without the old ones.
        let mut row = match &old {
            Some(p) if !kind_changed => p.clone(),
            _ => stored::resource_props(target),
        };
        row.extend(props([
            ("kind", Value::Int(asset.kind.into())),
            ("adoption", Value::Int(asset.adoption.into())),
        ]));
        let mut keep = std::collections::BTreeSet::new();
        let mut runtime_identity_changed = false;
        for intended in &asset.intended {
            let field = intended.field.as_ref().ok_or(Error::Invalid)?;
            keep.insert(field.name.as_str());
            let previous = match &old {
                Some(p) => tx.accepted_field(target, p, &field.name)?,
                None => None,
            };
            let same_value = previous
                .as_ref()
                .is_some_and(|prior| prior.field.as_ref() == Some(field));
            let same_claim = same_value
                && previous
                    .as_ref()
                    .is_some_and(|prior| prior.authority_id == intended.authority_id);
            tx.validate_equipment_change(asset.kind, field, kind_changed || !same_claim)?;
            if asset.kind == wire::AssetKind::Container as i32
                && matches!(
                    field.name.as_str(),
                    "runtime_object_id" | "runtime_lifetime"
                )
                && !same_value
            {
                runtime_identity_changed = true;
            }
            intent_changed |= tx.accept_field(target, &mut row, field, &intended.authority_id)?;
        }
        intent_changed |= tx.withdraw_fields(target, &mut row, |name| keep.contains(name))?;
        intent_changed |= tx.replace_source_mappings(target, &asset.sources)?;
        let mut evidence_changed = false;
        for (layer, observations) in [
            (Layer::Imported, &asset.imported),
            (Layer::Observed, &asset.observed),
        ] {
            evidence_changed |= tx.record_observations(
                target.asset,
                asset.kind,
                layer,
                observations,
                kind_changed,
                &known,
            )?;
        }
        if old.is_some() && evidence_changed && projection.is_none() {
            return Err(Error::Conflict);
        }
        let mut revision = match old.as_ref() {
            Some(p) => number(p, "revision")?,
            None => 0,
        };
        if intent_changed {
            revision = revision.checked_add(1).ok_or(Error::Limit)?;
        }
        if intent_changed {
            row.insert("revision".into(), int(revision)?);
            tx.save_resource(target, row, old.as_ref())?;
            if runtime_identity_changed {
                tx.bind_container_runtime(target, None)?;
            }
            tx.audit(&key, actor, "inventory.accepted", revision, now)?;
        }
        tx.commit()?;
        Ok(revision)
    }

    /// Read one current projection in a pinned transaction, with no durable touch.
    pub fn asset(&self, target: AssetRef) -> Result<wire::Asset> {
        let tx = self.begin()?;
        let root = tx.asset(target)?;
        let custom = tx.custom_values(target.asset)?;
        let evidence = tx.evidence(target.asset)?;
        let mut output = asset_projection(target, &root, &custom, &evidence, |_| true)?;
        output.sources = tx
            .source_mappings(target.asset)?
            .iter()
            .map(evidence::source_identity)
            .collect::<Result<_>>()?;
        tx.commit()?;
        Ok(output)
    }

    /// Stable pages expire on any concurrent application mutation. The host must
    /// pass an already authorized scope; this API never derives user permissions.
    pub fn assets(&self, after: Option<&str>, revision: Option<u64>, limit: u16) -> Result<Page> {
        if limit == 0 || limit > 128 {
            return Err(Error::Invalid);
        }
        if let Some(key) = after {
            bounded(key)?;
        }
        let tx = self.begin()?;
        let current = number(&tx.root, "revision")?;
        if revision.is_some_and(|r| r != current) {
            return Err(Error::Expired);
        }
        let after = after.unwrap_or(""); // The first page has an explicit empty lower bound.
        let rows = tx.query(
            "MATCH (n:OmAsset) WHERE n.asset_id>$after RETURN properties(n) AS p, n.asset_id AS ordering ORDER BY ordering LIMIT $limit",
            params([
                ("after", text(after)),
                ("limit", int(u64::from(limit) + 1)?),
            ]),
        )?;
        let mut assets = Vec::with_capacity(rows.len().min(usize::from(limit)));
        for p in rows.iter().take(usize::from(limit)) {
            assets.push(AssetSummary {
                target: stored::resource(p)?,
                kind: wire::AssetKind::try_from(number(p, "kind")? as i32)
                    .map_err(|_| Error::Corrupt)?,
                revision: number(p, "revision")?,
            });
        }
        let next = if rows.len() > usize::from(limit) {
            rows.get(usize::from(limit) - 1)
                .map(|p| string(p, "asset_id"))
                .transpose()?
        } else {
            None
        };
        tx.commit()?;
        Ok(Page {
            revision: current,
            assets,
            next,
        })
    }

    pub fn save_relation(
        &self,
        record: &Record,
        expected: Option<u64>,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        let Some(record::Body::Relation(relation)) = &record.wire().body else {
            return Err(Error::Invalid);
        };
        let mut tx = self.begin()?;
        let revision =
            tx.save_relation_inner(relation, expected, actor, now, RelationEdit::Record)?;
        tx.commit()?;
        Ok(revision)
    }

    pub fn relation(&self, id: omloom_contracts::ids::RelationId) -> Result<wire::Relation> {
        let tx = self.begin()?;
        let link = tx.link(id)?.ok_or(Error::Missing)?;
        tx.commit()?;
        Ok(link.wire())
    }
    /// One bounded native adjacency expansion; excess results are explicitly
    /// unavailable rather than an incomplete dependency set presented as complete.
    pub fn relations(&self, target: AssetRef, limit: u16) -> Result<Vec<wire::Relation>> {
        if limit == 0 || limit > 128 {
            return Err(Error::Invalid);
        }
        let tx = self.begin()?;
        tx.asset(target)?;
        let links = tx.links_of(target, usize::from(limit))?;
        tx.commit()?;
        Ok(links.iter().map(Link::wire).collect())
    }
}

impl Tx<'_> {
    pub(super) fn require_structural_relation_edit(&self, relation: &wire::Relation) -> Result<()> {
        // The descriptor and owner relation form one structure. Keeping the relation prevents
        // generic archival or retyping from stranding a retired position descriptor.
        for endpoint in [relation.from.as_ref(), relation.to.as_ref()]
            .into_iter()
            .flatten()
        {
            let target = AssetRef::try_from(endpoint).map_err(|_| Error::Invalid)?;
            let identity = format!("{}/{}", target.asset, target.incarnation);
            if relation.kind == wire::RelationKind::Contains as i32
                && relation.to.as_ref() == Some(endpoint)
                && self.get(&format!("position/{identity}"))?.is_some()
            {
                return Err(Error::Conflict);
            }
        }
        Ok(())
    }
    pub(super) fn remove_binding_relation(
        &mut self,
        relation: &wire::Relation,
        actor: &str,
        now: u64,
    ) -> Result<()> {
        self.remove_binding_relation_retaining_end(relation, actor, now, None)
    }
    pub(super) fn remove_binding_relation_retaining_end(
        &mut self,
        relation: &wire::Relation,
        actor: &str,
        now: u64,
        end: Option<&str>,
    ) -> Result<()> {
        let id = RelationId::parse(&relation.relation_id).map_err(|_| Error::Invalid)?;
        let link = self.link(id)?.ok_or(Error::Conflict)?;
        if link.wire() != *relation {
            return Err(Error::Conflict);
        }
        self.remove_physical_pose(&relation.relation_id)?;
        self.invalidate_cable_attachment(relation, end, None)?;
        self.delete_link(&link)?;
        self.audit(
            &format!("relation/{id}"),
            actor,
            "relation.removed",
            relation.revision.checked_add(1).ok_or(Error::Limit)?,
            now,
        )?;
        Ok(())
    }
    pub(super) fn save_typed_relation(
        &mut self,
        relation: &wire::Relation,
        expected: Option<u64>,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        self.save_relation_inner(relation, expected, actor, now, RelationEdit::Ordinary)
    }
    /// Places a resource created in this transaction before anything is placed in
    /// it: under its first physical parent, or on the host that runs it.
    pub(super) fn save_created_placement(
        &mut self,
        relation: &wire::Relation,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        self.save_relation_inner(relation, None, actor, now, RelationEdit::Created)
    }
    /// Stores again a relation this transaction took down: `prior` is how it
    /// stood, with the revision the new one follows.
    pub(super) fn save_rebound_relation(
        &mut self,
        relation: &wire::Relation,
        prior: &Link,
        actor: &str,
        now: u64,
    ) -> Result<u64> {
        self.save_relation_inner(
            relation,
            Some(prior.revision),
            actor,
            now,
            RelationEdit::Rebound(prior),
        )
    }
    pub(super) fn save_relation_retaining_end(
        &mut self,
        relation: &wire::Relation,
        expected: Option<u64>,
        actor: &str,
        now: u64,
        end: &str,
    ) -> Result<u64> {
        self.save_relation_inner(
            relation,
            expected,
            actor,
            now,
            RelationEdit::RetainingEnd(end),
        )
    }
    pub(super) fn save_physical_relation(
        &mut self,
        relation: &wire::Relation,
        actor: &str,
        now: u64,
        plan: &str,
        actual: bool,
    ) -> Result<u64> {
        self.save_relation_inner(
            relation,
            None,
            actor,
            now,
            RelationEdit::Physical { plan, actual },
        )
    }
    fn save_relation_inner(
        &mut self,
        relation: &wire::Relation,
        expected: Option<u64>,
        actor: &str,
        now: u64,
        edit: RelationEdit<'_>,
    ) -> Result<u64> {
        let (detached, retained_end) = match edit {
            RelationEdit::Ordinary
            | RelationEdit::Created
            | RelationEdit::Record
            | RelationEdit::Physical { .. } => (false, None),
            RelationEdit::Rebound(_) => (true, None),
            RelationEdit::RetainingEnd(end) => (true, Some(end)),
        };
        let from = AssetRef::try_from(relation.from.as_ref().ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
        let to = AssetRef::try_from(relation.to.as_ref().ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
        let from_row = self.asset(from)?;
        let to_row = self.asset(to)?;
        if number(&from_row, "adoption")? != wire::Adoption::Adopted as u64
            || number(&to_row, "adoption")? != wire::Adoption::Adopted as u64
        {
            return Err(Error::Invalid);
        }
        let from_kind = wire::AssetKind::try_from(number(&from_row, "kind")? as i32)
            .map_err(|_| Error::Corrupt)?;
        let to_kind = wire::AssetKind::try_from(number(&to_row, "kind")? as i32)
            .map_err(|_| Error::Corrupt)?;
        let kind = wire::RelationKind::try_from(relation.kind).map_err(|_| Error::Invalid)?;
        if !compatible(from_kind, to_kind, kind) {
            return Err(Error::Invalid);
        }
        if kind == wire::RelationKind::ConnectedTo {
            let port = if from_kind == wire::AssetKind::Port {
                from
            } else {
                to
            };
            if let Some(binding) = self.cable_binding_at(port)?
                && binding.relation_id != relation.relation_id
            {
                return Err(Error::Conflict);
            }
        }
        self.check_software_relation(from, from_kind, kind, &relation.relation_id)?;
        if kind == wire::RelationKind::RunsOn
            && from_kind == wire::AssetKind::VirtualMachine
            && to_kind == wire::AssetKind::SoftwareInstallation
            && to_row.get("virtualization_role").and_then(Value::as_str)
                != Some(omloom_contracts::workspace::VirtualizationRole::Hypervisor.as_str_name())
        {
            return Err(Error::Invalid);
        }
        let id = RelationId::parse(&relation.relation_id).map_err(|_| Error::Invalid)?;
        let stored = self.link(id)?;
        let old = match edit {
            RelationEdit::Rebound(prior) => {
                if stored.is_some() || prior.id != id {
                    return Err(Error::Corrupt);
                }
                Some(prior)
            }
            _ => stored.as_ref(),
        };
        if old.map(|old| old.revision) != expected {
            return Err(Error::Conflict);
        }
        let same_place =
            old.is_some_and(|old| old.from == from && old.to == to && old.kind == kind);
        if let Some(old) = old {
            if !same_place {
                self.require_structural_relation_edit(&old.wire())?;
            }
            self.check_software_relation_replacement(old, from, from_kind, to, kind, detached)?;
        }
        if kind == wire::RelationKind::MemberOf
            && from_kind == wire::AssetKind::AddressReference
            && to_kind == wire::AssetKind::Prefix
        {
            // Workspace commands authorize and validate these facts before writing.
            // Raw records check them here; correction rebinds validate the normalized result.
            if matches!(edit, RelationEdit::Record) {
                let fact = self
                    .get(&format!("network/{}/{}", from.asset, from.incarnation))?
                    .ok_or(Error::Missing)?;
                let prefix = self
                    .get(&format!("network/{}/{}", to.asset, to.incarnation))?
                    .ok_or(Error::Missing)?;
                if prefix.contains_key("address_space")
                    && let Some(binding) = fact.get("binding")
                {
                    let binding = binding.as_str().ok_or(Error::Corrupt)?;
                    let allocation = self
                        .get(&format!("network/{binding}"))?
                        .ok_or(Error::Missing)?;
                    let address = string(&fact, "address")?
                        .parse()
                        .map_err(|_| Error::Corrupt)?;
                    prefix_allocation_matches(&allocation, &prefix, address)?;
                }
                prefix_fact_matches(&fact, &prefix)?;
            }
            // The shared transaction serializes the address owner's single selected prefix.
            let occupied = self.query(
                "MATCH (a:OmAsset {asset_id:$asset})-[r:MEMBER_OF]->(p:OmAsset) WHERE p.kind=$prefix AND r.relation_id<>$id RETURN {} AS p LIMIT 1",
                params([
                    ("asset", text(from.asset.to_string())),
                    ("id", text(id.to_string())),
                    ("prefix", int(wire::AssetKind::Prefix as u64)?),
                ]),
            )?;
            if !occupied.is_empty() {
                return Err(Error::Conflict);
            }
        }
        let placement = match kind {
            wire::RelationKind::InstalledIn => Some((from, to)),
            wire::RelationKind::Contains | wire::RelationKind::HasPort => Some((to, from)),
            _ => None,
        };
        if let Some((child, parent)) = placement {
            if number(&self.asset(child)?, "kind")? == wire::AssetKind::PhysicalPosition as u64 {
                let position = self
                    .get(&format!("position/{}/{}", child.asset, child.incarnation))?
                    .ok_or(Error::Incomplete)?;
                if string(&position, "parent")?
                    != format!("positions/{}/{}", parent.asset, parent.incarnation)
                {
                    return Err(Error::Conflict);
                }
            }
            if !matches!(edit, RelationEdit::Created) {
                self.check_physical_parent(child, parent, id)?;
            }
        } else if kind == wire::RelationKind::RunsOn && !matches!(edit, RelationEdit::Created) {
            self.check_placement_cycle(from, to, Some(id))?;
        }
        if kind == wire::RelationKind::InstalledIn && to_kind == wire::AssetKind::PhysicalPosition {
            match edit {
                RelationEdit::Physical {
                    plan,
                    actual: false,
                } => {
                    self.check_physical_lock("physical-slot", to, Some(plan))?;
                }
                // A report of performed work preserves the future hold for reconciliation.
                RelationEdit::Physical { actual: true, .. } => {}
                _ => self.check_physical_lock("physical-slot", to, None)?,
            }
            let occupied = self.query(
                "MATCH (p:OmAsset {asset_id:$position})<-[r:INSTALLED_IN]-(item:OmAsset) WHERE r.relation_id<>$id RETURN {} AS p LIMIT 1",
                params([
                    ("position", text(asset_key(to))),
                    ("id", text(id.to_string())),
                ]),
            )?;
            if !occupied.is_empty() {
                return Err(Error::Conflict);
            }
        }
        if kind == wire::RelationKind::Contains
            && from_kind == wire::AssetKind::Interface
            && to_kind == wire::AssetKind::AddressReference
        {
            // Validate the proposed owner before either explicit or automatic attachment commits.
            self.check_bound_address_owner(to, from)?;
        }
        if !detached
            && same_place
            && old.is_some_and(|prior| prior.authority == relation.authority_id)
        {
            return expected.ok_or(Error::Corrupt);
        }
        let revision = expected.unwrap_or(0).checked_add(1).ok_or(Error::Limit)?;
        if let Some(prior) = old {
            self.invalidate_cable_attachment(
                &prior.wire(),
                retained_end,
                same_place.then_some(revision),
            )?;
            if !same_place {
                self.remove_physical_pose(&relation.relation_id)?;
            }
        }
        if kind == wire::RelationKind::InstalledIn && to_kind == wire::AssetKind::PhysicalPosition {
            self.clear_position_empty_report(to)?;
        }
        if kind == wire::RelationKind::RunsOn && from_kind == wire::AssetKind::VirtualMachine {
            self.require_no_pending_operations(from)?;
        }
        if kind == wire::RelationKind::RunsOn && from_kind == wire::AssetKind::Container {
            self.bind_container_runtime(from, Some(to))?;
        }
        self.put_link(
            &Link {
                id,
                kind,
                from,
                to,
                revision,
                authority: relation.authority_id.clone(),
                actor: (kind == wire::RelationKind::InstalledIn).then(|| actor.to_owned()),
            },
            stored.as_ref(),
        )?;
        self.audit(
            &format!("relation/{id}"),
            actor,
            "relation.accepted",
            revision,
            now,
        )?;
        Ok(revision)
    }
    fn physical_parent(
        &self,
        child: AssetRef,
        skip: Option<RelationId>,
    ) -> Result<Option<AssetRef>> {
        let mut found = None;
        for query in [
            "MATCH (a:OmAsset {asset_id:$asset})-[r:INSTALLED_IN]->(p:OmAsset) WHERE $skip IS NULL OR r.relation_id<>$skip RETURN {asset_id:p.asset_id, incarnation:p.incarnation} AS p LIMIT 2",
            "MATCH (a:OmAsset {asset_id:$asset})<-[r:`CONTAINS`|HAS_PORT]-(p:OmAsset) WHERE $skip IS NULL OR r.relation_id<>$skip RETURN {asset_id:p.asset_id, incarnation:p.incarnation} AS p LIMIT 2",
        ] {
            for row in self.query(query, ancestry(child, skip))? {
                if found.replace(stored::resource(&row)?).is_some() {
                    return Err(Error::Conflict);
                }
            }
        }
        Ok(found)
    }
    fn check_physical_parent(
        &self,
        child: AssetRef,
        parent: AssetRef,
        skip: RelationId,
    ) -> Result<()> {
        if self.physical_parent(child, Some(skip))?.is_some() {
            return Err(Error::Conflict);
        }
        self.check_placement_cycle(child, parent, Some(skip))
    }
    pub(super) fn check_placement_cycle(
        &self,
        child: AssetRef,
        parent: AssetRef,
        skip: Option<RelationId>,
    ) -> Result<()> {
        // Execution placement and containment have opposite stored arrows but share ancestry.
        // A service may run on several hosts; None excludes no existing relation.
        let mut pending = vec![parent];
        let mut seen = std::collections::BTreeSet::from([parent]);
        while let Some(node) = pending.pop() {
            if node == child {
                return Err(Error::Invalid);
            }
            let physical = self.physical_parent(node, skip)?;
            let hosts = self.query(
                "MATCH (a:OmAsset {asset_id:$asset})-[r:RUNS_ON]->(p:OmAsset) WHERE $skip IS NULL OR r.relation_id<>$skip RETURN {asset_id:p.asset_id, incarnation:p.incarnation} AS p LIMIT 129",
                ancestry(node, skip),
            )?;
            if hosts.len() > 128 {
                return Err(Error::Limit);
            }
            for ancestor in physical
                .into_iter()
                .map(Ok)
                .chain(hosts.iter().map(stored::resource))
            {
                let ancestor = ancestor?;
                if seen.contains(&ancestor) {
                    continue;
                }
                if seen.len() == 1024 {
                    return Err(Error::Limit);
                }
                seen.insert(ancestor);
                pending.push(ancestor);
            }
        }
        Ok(())
    }
}

fn ancestry(asset: AssetRef, skip: Option<RelationId>) -> Option<HashMap<String, Value>> {
    params([
        ("asset", text(asset_key(asset))),
        ("skip", skip.map_or(Value::Null, |id| text(id.to_string()))),
    ])
}

pub(super) fn compatible(
    from: wire::AssetKind,
    to: wire::AssetKind,
    kind: wire::RelationKind,
) -> bool {
    use wire::{AssetKind as K, RelationKind as R};
    match kind {
        R::InstalledIn => matches!(
            (from, to),
            (K::Device, K::Rack | K::Site | K::Location)
                | (K::Rack, K::Site | K::Location)
                | (K::Location, K::Site | K::Location)
                | (K::PhysicalComponent | K::Device, K::PhysicalPosition)
        ),
        R::Contains => matches!(
            (from, to),
            (K::Device, K::Device | K::Interface | K::AddressReference)
                | (
                    K::VirtualMachine | K::Interface,
                    K::Interface | K::AddressReference
                )
                | (K::Service, K::Interface | K::AddressReference)
                | (
                    K::SoftwareInstallation,
                    K::Interface | K::AddressReference | K::Service | K::SoftwareInstallation
                )
                | (K::Device | K::VirtualMachine, K::SoftwareInstallation)
                | (K::Service, K::SoftwareInstallation)
                | (K::Service, K::ProviderAccount)
                | (K::Workload, K::Container | K::Service)
                | (
                    K::Device | K::Rack | K::Port | K::PhysicalComponent,
                    K::PhysicalPosition
                )
                | (K::Port, K::Interface)
                | (
                    K::Container,
                    K::Service | K::Interface | K::SoftwareInstallation
                )
        ),
        R::HasPort => matches!((from, to), (K::Device | K::PhysicalComponent, K::Port)),
        R::Carries => matches!((from, to), (K::Port, K::Interface)),
        R::ConnectedTo => matches!((from, to), (K::Port, K::Cable) | (K::Cable, K::Port)),
        R::AssignedTo => matches!((from, to), (K::IpAddress, K::Interface)),
        R::RunsOn => matches!(
            (from, to),
            (K::VirtualMachine, K::Device | K::SoftwareInstallation)
                | (K::Service, K::Device | K::VirtualMachine)
                | (K::Workload | K::Container, K::SoftwareInstallation)
        ),
        R::StoredOn => matches!((from, to), (K::VirtualMachine, K::Storage)),
        R::On => matches!(
            (from, to),
            (K::Storage | K::Vrf, K::Device)
                | (K::Interface, K::Vlan | K::L2Domain | K::Vrf)
                | (K::VirtualMachine, K::L2Domain)
        ),
        R::Uses => matches!(
            (from, to),
            (K::Device, K::Interface) | (K::Vrf, K::AddressSpace)
        ),
        R::PoweredBy => matches!(
            (from, to),
            (K::Device | K::PhysicalComponent, K::Port)
                | (K::Port, K::PowerFeed)
                | (
                    K::PowerFeed,
                    K::Device | K::PhysicalComponent | K::PowerFeed
                )
        ),
        R::Manages => matches!(
            (from, to),
            (K::Device, K::Device) | (K::Service, K::Device | K::VirtualMachine)
        ),
        R::MemberOf => matches!(
            (from, to),
            (K::Interface, K::Lag) | (K::Device, K::Cluster) | (K::AddressReference, K::Prefix)
        ),
        R::DependsOn => matches!((from, to), (K::Service, K::Service | K::Device)),
        R::ReleaseOf => from == K::SoftwareRelease && to == K::SoftwareProduct,
        R::InstalledRelease => from == K::SoftwareInstallation && to == K::SoftwareRelease,
        R::Unspecified => false,
    }
}
