use super::*;
use crate::disk::table::{Column, Table, Type, table};
use api::{AssignmentMode as Mode, ResponsibilityFacet as Facet, ResponsibilityStatus as Status};
mod graph;

const FACET: Column = Column::new("facet", Type::Int).required();
const MODE: Column = Column::new("mode", Type::Int).required();
/// Equal for one party in one facet, so a filter finds its declarations directly.
const PARTY: Column = Column::new("party", Type::Text).indexed();
/// The relation an inherited declaration follows, at the revision it was accepted.
const SOURCE_RELATION: Column = Column::new("source_relation", Type::Text);
const SOURCE_REVISION: Column = Column::new("source_revision", Type::Int);

/// What is declared for one facet of one resource. What follows from declarations of
/// others is resolved on reading and never stored.
pub(in crate::disk) static RESPONSIBILITY: Table = table!(
    "OmResponsibility",
    "declaration_id",
    |_| Ok(Class::Inventory),
    &[
        stored::ASSET_ID.indexed(),
        stored::INCARNATION,
        FACET,
        MODE,
        PARTY,
        Column::new("issuer", Type::Text),
        Column::new("subject", Type::Text),
        Column::new("party_kind", Type::Int),
        Column::new("party_name", Type::Text),
        Column::new("contact", Type::Text),
        Column::new("contact_kind", Type::Int),
        SOURCE_RELATION,
        SOURCE_REVISION,
    ],
);

const MAX_ANCESTORS: usize = 64;
const FACETS: [Facet; 5] = [
    Facet::ClaimedOwner,
    Facet::Operator,
    Facet::Beneficiary,
    Facet::AccountController,
    Facet::Creator,
];

impl Tx<'_> {
    pub(super) fn workload_ownership(
        &self,
        context: &Context,
        rows: &[Properties],
        hints: &mut [api::ItemContext],
    ) -> Result<()> {
        if rows.len() != hints.len() || rows.len() > MAX_PAGE {
            return Err(Error::Limit);
        }
        let mut masks = BTreeMap::new();
        for (row, hint) in rows.iter().zip(hints.iter()) {
            let kind = number(row, "kind")? as i32;
            if !matches!(
                wire::AssetKind::try_from(kind),
                Ok(wire::AssetKind::Workload | wire::AssetKind::Container)
            ) {
                continue;
            }
            let target = parse_target(hint.target.as_ref())?;
            if context.field(target, kind, "claimed_owner", false) {
                masks.insert(target, 1);
            }
        }
        if masks.is_empty() {
            return Ok(());
        }
        let graph = graph::Graph::load_owner_summary(self, masks)?;
        for (row, hint) in rows.iter().zip(hints.iter_mut()) {
            let kind = number(row, "kind")? as i32;
            if !matches!(
                wire::AssetKind::try_from(kind),
                Ok(wire::AssetKind::Workload | wire::AssetKind::Container)
            ) {
                continue;
            }
            let target = parse_target(hint.target.as_ref())?;
            if context.field(target, kind, "claimed_owner", false) {
                hint.responsibility =
                    Some(graph.resolve_summary(context, target, Facet::ClaimedOwner)?);
            }
        }
        Ok(())
    }
}

fn qualified(
    child: AssetRef,
    child_kind: wire::AssetKind,
    parent: AssetRef,
    parent_kind: wire::AssetKind,
    relation: &wire::Relation,
    administrative: bool,
) -> Result<bool> {
    use wire::{AssetKind as K, RelationKind as R};
    if child == parent {
        return Ok(false);
    }
    let from = parse_target(relation.from.as_ref())?;
    let to = parse_target(relation.to.as_ref())?;
    let kind = R::try_from(relation.kind).map_err(|_| Error::Corrupt)?;
    Ok(match kind {
        R::Contains if from == parent && to == child => matches!(
            (parent_kind, child_kind),
            (
                K::Device,
                K::Device | K::Interface | K::SoftwareInstallation | K::AddressReference
            ) | (
                K::VirtualMachine,
                K::Interface | K::SoftwareInstallation | K::AddressReference
            ) | (K::Interface, K::Interface | K::AddressReference)
                | (K::Port, K::Interface)
                | (
                    K::SoftwareInstallation,
                    K::Interface | K::Service | K::AddressReference | K::SoftwareInstallation
                )
                | (
                    K::Service,
                    K::Interface
                        | K::SoftwareInstallation
                        | K::ProviderAccount
                        | K::AddressReference
                )
                | (K::Workload, K::Container | K::Service)
                | (
                    K::Container,
                    K::Service | K::Interface | K::SoftwareInstallation
                )
        ),
        R::HasPort if from == parent && to == child => {
            matches!(parent_kind, K::Device | K::PhysicalComponent) && child_kind == K::Port
        }
        R::Carries if from == parent && to == child => {
            parent_kind == K::Port && child_kind == K::Interface
        }
        R::RunsOn if administrative && from == child && to == parent => matches!(
            (parent_kind, child_kind),
            (K::Device | K::SoftwareInstallation, K::VirtualMachine)
                | (K::Device | K::VirtualMachine, K::Service)
        ),
        _ => false,
    })
}

fn field_name(facet: Facet) -> Result<&'static str> {
    match facet {
        Facet::ClaimedOwner => Ok("claimed_owner"),
        Facet::Operator => Ok("operator"),
        Facet::Beneficiary => Ok("beneficiary"),
        Facet::AccountController => Ok("account_controller"),
        Facet::Creator => Ok("creator"),
        Facet::Unspecified => Err(Error::Invalid),
    }
}
fn inheritable(facet: Facet) -> bool {
    matches!(facet, Facet::ClaimedOwner | Facet::Operator)
}
pub(super) fn validate_filter(filter: &api::ResponsibilityFilter) -> Result<Facet> {
    let facet = Facet::try_from(filter.facet).map_err(|_| Error::Invalid)?;
    field_name(facet)?;
    bounded_value("issuer", &filter.issuer, 256)?;
    bounded_value("subject", &filter.subject, 256)?;
    Ok(facet)
}
fn declaration(target: AssetRef, facet: Facet) -> String {
    format!("{}/{}", asset_key(target), facet as i32)
}
fn party_lookup(facet: Facet, issuer: &str, subject: &str) -> String {
    let mut hash = Sha256::new();
    hash.update((facet as i32).to_be_bytes());
    for value in [issuer, subject] {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    base16ct::lower::encode_string(&hash.finalize())
}
/// Checks required single-line text; `name` is the field reported on refusal.
pub(super) fn bounded_value(name: &str, value: &str, max: usize) -> Result<()> {
    let reason = if value.trim().is_empty() {
        FieldReason::Required
    } else if value.len() > max {
        FieldReason::TooLong { bytes: max }
    } else if value.chars().any(char::is_control) {
        FieldReason::ControlCharacters
    } else {
        return Ok(());
    };
    Err(Error::field(name, reason))
}
fn assignment_props(target: AssetRef, value: &api::ResponsibilityAssignment) -> Result<Properties> {
    let facet = Facet::try_from(value.facet).map_err(|_| Error::Invalid)?;
    field_name(facet)?;
    let mode = Mode::try_from(value.mode).map_err(|_| Error::Invalid)?;
    let mut row = stored::resource_props(target);
    row.extend(props([
        (FACET.name, int(value.facet as u64)?),
        (MODE.name, int(value.mode as u64)?),
    ]));
    match mode {
        Mode::Explicit => {
            if value.source_relation.is_some() || value.source_revision.is_some() {
                return Err(Error::Invalid);
            }
            let party = value
                .party
                .as_ref()
                .ok_or_else(|| Error::field("party", FieldReason::Required))?;
            bounded_value("party.issuer", &party.issuer, 256)?;
            bounded_value("party.subject", &party.subject, 256)?;
            bounded_value("party.name", &party.name, 160)?;
            if !matches!(
                api::PartyKind::try_from(party.kind),
                Ok(api::PartyKind::Individual
                    | api::PartyKind::Organization
                    | api::PartyKind::Team)
            ) {
                return Err(Error::field("party.kind", FieldReason::UnknownChoice));
            }
            row.extend(props([
                ("issuer", text(&party.issuer)),
                ("subject", text(&party.subject)),
                ("party_kind", int(party.kind as u64)?),
                ("party_name", text(&party.name)),
                (
                    PARTY.name,
                    text(party_lookup(facet, &party.issuer, &party.subject)),
                ),
            ]));
        }
        Mode::Inherit if inheritable(facet) && value.party.is_none() && value.contact.is_none() => {
            match (&value.source_relation, value.source_revision) {
                (Some(id), Some(revision)) if revision > 0 => {
                    id.parse::<RelationId>().map_err(|_| Error::Invalid)?;
                    row.extend(source(id, revision)?);
                }
                (None, None) => {}
                _ => return Err(Error::Invalid),
            }
        }
        Mode::Unassigned
            if value.party.is_none()
                && value.source_relation.is_none()
                && value.source_revision.is_none()
                && value.contact.is_none() => {}
        _ => return Err(Error::Invalid),
    }
    if let Some(contact) = &value.contact {
        typed_values::locator("contact", value.contact_kind, contact)?;
        row.insert("contact".into(), text(contact));
        if value.contact_kind != api::LocatorKind::Unspecified as i32 {
            row.insert("contact_kind".into(), int(value.contact_kind as u64)?);
        }
    } else if value.contact_kind != api::LocatorKind::Unspecified as i32 {
        return Err(Error::Invalid);
    }
    Ok(row)
}
fn source(relation: &str, revision: u64) -> Result<Properties> {
    Ok(props([
        (SOURCE_RELATION.name, text(relation)),
        (SOURCE_REVISION.name, int(revision)?),
    ]))
}
fn read_assignment(row: &Properties) -> Result<api::ResponsibilityAssignment> {
    let mode = number(row, MODE.name)? as i32;
    Ok(api::ResponsibilityAssignment {
        facet: number(row, FACET.name)? as i32,
        mode,
        party: if mode == Mode::Explicit as i32 {
            Some(api::PartyRef {
                issuer: string(row, "issuer")?,
                subject: string(row, "subject")?,
                kind: number(row, "party_kind")? as i32,
                name: string(row, "party_name")?,
            })
        } else {
            None
        },
        source_relation: row
            .get(SOURCE_RELATION.name)
            .and_then(Value::as_str)
            .map(str::to_owned),
        source_revision: row
            .get(SOURCE_REVISION.name)
            .and_then(Value::as_int)
            .map(|v| v as u64),
        contact: row
            .get("contact")
            .and_then(Value::as_str)
            .map(str::to_owned),
        contact_kind: typed_values::read_kind(row, "contact_kind")?,
    })
}

impl Store {
    pub(super) fn workspace_responsibility(
        &self,
        context: &Context,
        request: api::Responsibility,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let mut transfer = self.responsibility_transfer(
            context,
            api::ResponsibilityTransfer {
                entries: vec![request],
            },
            working,
            now,
        )?;
        Ok(reply(api::reply::Result::Responsibility(
            transfer.entries.pop().ok_or(Error::Corrupt)?,
        )))
    }
    pub(super) fn responsibility_transfer(
        &self,
        context: &Context,
        request: api::ResponsibilityTransfer,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::ResponsibilityTransferState> {
        if request.entries.is_empty() || request.entries.len() > MAX_PAGE {
            return Err(Error::Limit);
        }
        let action = api::ResponsibilityAction::try_from(request.entries[0].action)
            .map_err(|_| Error::Invalid)?;
        if action == api::ResponsibilityAction::Unspecified {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin()?;
        let mut targets = BTreeSet::new();
        let mut masks = BTreeMap::new();
        for entry in &request.entries {
            if action == api::ResponsibilityAction::Read
                && (!entry.changes.is_empty() || entry.expected.is_some())
            {
                return Err(Error::Invalid);
            }
            if entry.action != action as i32
                || !targets.insert(parse_target(entry.target.as_ref())?)
            {
                return Err(Error::Invalid);
            }
        }
        let root_rows = if action == api::ResponsibilityAction::Read {
            let keys = targets
                .iter()
                .map(|target| text(asset_key(*target)))
                .collect();
            tx.query(
                "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN {asset_id:n.asset_id,incarnation:n.incarnation,kind:n.kind,adoption:n.adoption,revision:n.revision} AS p",
                params([("keys", Value::Array(keys))]),
            )?
            .into_iter()
            .map(|row| stored::resource(&row).map(|target| (target, row)))
            .collect::<Result<BTreeMap<_, _>>>()?
        } else {
            BTreeMap::new()
        };
        let selection =
            tx.selection(context, working, action != api::ResponsibilityAction::Read)?;
        for entry in &request.entries {
            let target = parse_target(entry.target.as_ref())?;
            let kind = if action == api::ResponsibilityAction::Read {
                if !entry.changes.is_empty() || entry.expected.is_some() {
                    return Err(Error::Invalid);
                }
                let row = root_rows.get(&target).ok_or(Error::Missing)?;
                let kind = number(row, "kind")? as i32;
                if number(row, "adoption")? != wire::Adoption::Adopted as u64 {
                    return Err(Error::Missing);
                }
                if !context.readable(target, kind) {
                    return Err(Error::Denied);
                }
                selection.contains(target, &tx)?;
                kind
            } else {
                tx.change_responsibility(context, entry, working, now)?
            };
            let mut mask = 0;
            for facet in [Facet::ClaimedOwner, Facet::Operator] {
                if context.field(target, kind, field_name(facet)?, false)
                    || entry
                        .changes
                        .iter()
                        .any(|change| change.facet == facet as i32)
                {
                    mask |= 1 << (facet as i32 - 1);
                }
            }
            masks.insert(target, mask);
        }
        drop(root_rows);
        let targets: Vec<_> = targets.into_iter().collect();
        let graph = graph::Graph::load(&tx, masks)?;
        let mut entries = Vec::with_capacity(targets.len());
        let mut reply_bytes = 64usize;
        for entry in &request.entries {
            for change in &entry.changes {
                graph.resolve(
                    context,
                    parse_target(entry.target.as_ref())?,
                    Facet::try_from(change.facet).map_err(|_| Error::Invalid)?,
                )?;
            }
            let state = tx.responsibility_state(
                context,
                parse_target(entry.target.as_ref())?,
                &graph,
                entry.include_sources,
            )?;
            reply_bytes = reply_bytes
                .checked_add(state.encoded_len())
                .and_then(|bytes| bytes.checked_add(16))
                .ok_or(Error::Limit)?;
            if reply_bytes > MAX_REPLY_BYTES {
                return Err(Error::Limit);
            }
            entries.push(state);
        }
        let revision = if action == api::ResponsibilityAction::Preview {
            number(&tx.root, "revision")?
        } else {
            tx.commit()?
        };
        for entry in &mut entries {
            entry.revision = revision;
        }
        Ok(api::ResponsibilityTransferState { entries, revision })
    }
}

impl Tx<'_> {
    fn change_responsibility(
        &mut self,
        context: &Context,
        request: &api::Responsibility,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<i32> {
        let target = parse_target(request.target.as_ref())?;
        let action =
            api::ResponsibilityAction::try_from(request.action).map_err(|_| Error::Invalid)?;
        if action == api::ResponsibilityAction::Unspecified || request.changes.len() > FACETS.len()
        {
            return Err(Error::Invalid);
        }
        let writing = action != api::ResponsibilityAction::Read;
        if !writing && (!request.changes.is_empty() || request.expected.is_some()) {
            return Err(Error::Invalid);
        }
        let tx = self;
        tx.selection(context, working, writing)?
            .contains(target, tx)?;
        let row = tx.visible_asset(context, target)?;
        let kind = number(&row, "kind")? as i32;
        let mut changed = false;
        if writing {
            if request.expected != Some(number(&row, "revision")?)
                || request.changes.is_empty()
                || working.expected != Some(number(&tx.root, "revision")?)
            {
                return Err(Error::Conflict);
            }
            let mut seen = BTreeSet::new();
            for (index, requested) in request.changes.iter().enumerate() {
                let mut assignment = requested.clone();
                let facet = Facet::try_from(assignment.facet).map_err(|_| Error::Invalid)?;
                let field = field_name(facet)?;
                if !seen.insert(assignment.facet) {
                    return Err(Error::Invalid);
                }
                if !context.field(target, kind, field, true) {
                    return Err(Error::Denied);
                }
                if assignment.mode == Mode::Inherit as i32 && assignment.source_relation.is_none() {
                    let mut source = None;
                    for link in tx.responsibility_relations(target, false)? {
                        match tx.responsibility_source(target, &link.wire(), false) {
                            Ok(_) if source.is_some() => return Err(Error::Incomplete),
                            Ok(_) => source = Some(link),
                            Err(Error::Invalid) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    if let Some(source) = source {
                        assignment.source_relation = Some(source.id.to_string());
                        assignment.source_revision = Some(source.revision);
                    }
                }
                let data = assignment_props(target, &assignment)
                    .map_err(|error| error.within(format_args!("changes[{index}]")))?;
                if let Some(id) = &assignment.source_relation {
                    let id = RelationId::parse(id).map_err(|_| Error::Missing)?;
                    let relation = tx.link(id)?.ok_or(Error::Missing)?;
                    if assignment.source_revision != Some(relation.revision) {
                        return Err(Error::Conflict);
                    }
                    let parent = tx.responsibility_source(target, &relation.wire(), true)?;
                    let parent_row = tx.visible_asset(context, parent)?;
                    let parent_kind = number(&parent_row, "kind")? as i32;
                    if !context.field(target, kind, "relations", false)
                        || !context.field(parent, parent_kind, "relations", false)
                        || !context.field(parent, parent_kind, field, false)
                    {
                        return Err(Error::Denied);
                    }
                }
                let key = declaration(target, facet);
                let old = tx.find(&RESPONSIBILITY, &key)?;
                if !data.contains_key("contact")
                    && old.as_ref().is_some_and(|row| row.contains_key("contact"))
                    && !context.field(target, kind, &format!("{field}.contact"), false)
                {
                    return Err(Error::Denied);
                }
                if (old.as_ref().and_then(|row| row.get("contact")) != data.get("contact")
                    || old.as_ref().and_then(|row| row.get("contact_kind"))
                        != data.get("contact_kind"))
                    && !context.field(target, kind, &format!("{field}.contact"), true)
                {
                    return Err(Error::Denied);
                }
                changed |= tx.save_against(&RESPONSIBILITY, &key, data, old.as_ref())?;
            }
            if changed {
                tx.workspace_advance(target, &context.actor, "responsibility.accepted", now)?;
            }
        }
        Ok(kind)
    }
    pub(super) fn placement_inheritance(
        &self,
        context: &Context,
        target: AssetRef,
        relation: &wire::Relation,
    ) -> Result<Vec<api::EffectiveResponsibility>> {
        let mut mask = 0;
        for facet in [Facet::ClaimedOwner, Facet::Operator] {
            if context.field(
                target,
                wire::AssetKind::VirtualMachine as i32,
                field_name(facet)?,
                false,
            ) {
                mask |= 1 << (facet as i32 - 1);
            }
        }
        let graph = graph::Graph::load(self, [(target, mask)].into())?;
        let mut affected = Vec::new();
        for facet in [Facet::ClaimedOwner, Facet::Operator] {
            if mask & (1 << (facet as i32 - 1)) != 0
                && let Some(assignment) = graph.assignment(target, facet)
                && assignment.mode == Mode::Inherit as i32
                && assignment.source_relation.as_deref() == Some(relation.relation_id.as_str())
                && assignment.source_revision == Some(relation.revision)
            {
                let mut value = graph.resolve(context, target, facet)?;
                // Placement review needs the affected party, not its contact
                // route or independently addressable source metadata.
                value.contact = None;
                value.contact_kind = api::LocatorKind::Unspecified as i32;
                value.source = None;
                value.source_revision = None;
                affected.push(value);
            }
        }
        Ok(affected)
    }

    fn responsibility_state(
        &self,
        context: &Context,
        target: AssetRef,
        graph: &graph::Graph,
        include_sources: bool,
    ) -> Result<api::ResponsibilityState> {
        let tx = self;
        let row = graph.asset(target)?;
        let kind = number(row, "kind")? as i32;
        let item = api::Item {
            target: Some(target_wire(target)),
            kind,
            revision: number(row, "revision")?,
            fields: Vec::new(),
        };
        let mut result = api::ResponsibilityState {
            item: Some(item),
            revision: number(&tx.root, "revision")?,
            ..Default::default()
        };
        for facet in FACETS {
            let field = field_name(facet)?;
            if context.field(target, kind, field, true) {
                result.writable.push(facet as i32);
            }
            if !context.field(target, kind, field, false) {
                continue;
            }
            if context.field(target, kind, &format!("{field}.contact"), false) {
                result.fully_readable.push(facet as i32);
            }
            if let Some(local) = graph.assignment(target, facet) {
                let mut declaration = local.clone();
                if !context.field(target, kind, &format!("{field}.contact"), false) {
                    declaration.contact = None;
                    declaration.contact_kind = api::LocatorKind::Unspecified as i32;
                }
                if let Some(id) = &declaration.source_relation
                    && (!context.field(target, kind, "relations", false)
                        || !graph.source_disclosable(context, target, id)?)
                {
                    declaration.source_relation = None;
                    declaration.source_revision = None;
                }
                result.assignments.push(declaration);
            }
            result
                .effective
                .push(graph.resolve(context, target, facet)?);
        }
        if include_sources && context.field(target, kind, "relations", false) {
            let links = tx.responsibility_relations(
                target,
                matches!(
                    wire::AssetKind::try_from(kind),
                    Ok(wire::AssetKind::VirtualMachine | wire::AssetKind::Service)
                ),
            )?;
            let mut candidates = Vec::with_capacity(links.len());
            let mut parents = BTreeSet::new();
            for link in links {
                let parent = if link.kind == wire::RelationKind::RunsOn {
                    link.to
                } else {
                    link.from
                };
                parents.insert(parent);
                candidates.push((link.wire(), parent));
            }
            if candidates.is_empty() {
                return Ok(result);
            }
            let keys = parents
                .iter()
                .map(|parent| text(asset_key(*parent)))
                .collect();
            let parent_rows = tx
                .query(
                    "UNWIND $keys AS key MATCH (p:OmAsset {asset_id:key}) RETURN properties(p) AS p",
                    params([("keys", Value::Array(keys))]),
                )?
                .into_iter()
                .map(|row| stored::resource(&row).map(|target| (target, row)))
                .collect::<Result<BTreeMap<_, _>>>()?;
            for (relation, parent) in candidates {
                let Some(parent_row) = parent_rows.get(&parent) else {
                    continue;
                };
                let pk = wire::AssetKind::try_from(number(parent_row, "kind")? as i32)
                    .map_err(|_| Error::Corrupt)?;
                let ck = wire::AssetKind::try_from(kind).map_err(|_| Error::Corrupt)?;
                if !qualified(target, ck, parent, pk, &relation, true)?
                    || number(parent_row, "adoption")? != wire::Adoption::Adopted as u64
                    || !context.field(parent, pk as i32, "name", false)
                    || !context.field(parent, pk as i32, "relations", false)
                {
                    continue;
                }
                let facets: Vec<_> = [Facet::ClaimedOwner, Facet::Operator]
                    .into_iter()
                    .filter(|facet| {
                        context.field(
                            parent,
                            pk as i32,
                            field_name(*facet).expect("known facet"),
                            false,
                        ) && context.field(
                            target,
                            kind,
                            field_name(*facet).expect("known facet"),
                            true,
                        )
                    })
                    .map(|f| f as i32)
                    .collect();
                if facets.is_empty() {
                    continue;
                }
                let fields = parent_row
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|name| wire::Field {
                        name: "name".into(),
                        value: Some(field::Value::Text(name.into())),
                    })
                    .into_iter()
                    .collect();
                result.sources.push(api::ResponsibilitySource {
                    relation: Some(relation),
                    parent: Some(api::Item {
                        target: Some(target_wire(parent)),
                        kind: pk as i32,
                        revision: number(parent_row, "revision")?,
                        fields,
                    }),
                    facets,
                });
            }
        }
        Ok(result)
    }
}

impl Tx<'_> {
    // Both source discovery and editing inspect parent bindings, never all children.
    fn responsibility_relations(
        &self,
        target: AssetRef,
        include_hosting: bool,
    ) -> Result<Vec<Link>> {
        let child = || params([("asset", text(target.asset.to_string()))]);
        let mut links = self.links(
            &format!(
                "MATCH (o:OmAsset {{asset_id:$asset}})<-[r:`CONTAINS`|HAS_PORT|CARRIES]-(s:OmAsset) RETURN {FACTS} AS p LIMIT 129"
            ),
            child(),
        )?;
        if include_hosting {
            links.extend(self.links(
                &format!(
                    "MATCH (s:OmAsset {{asset_id:$asset}})-[r:RUNS_ON]->(o:OmAsset) RETURN {FACTS} AS p LIMIT 129"
                ),
                child(),
            )?);
        }
        if links.len() > 128 {
            return Err(Error::Limit);
        }
        Ok(links)
    }

    pub(in super::super) fn initialize_responsibility(
        &mut self,
        child: AssetRef,
        relation: &wire::Relation,
    ) -> Result<()> {
        match self.responsibility_source(child, relation, false) {
            Ok(_) => {}
            Err(Error::Invalid) => return Ok(()),
            Err(error) => return Err(error),
        }
        for facet in [Facet::ClaimedOwner, Facet::Operator] {
            let assignment = api::ResponsibilityAssignment {
                facet: facet as i32,
                mode: Mode::Inherit as i32,
                source_relation: Some(relation.relation_id.clone()),
                source_revision: Some(relation.revision),
                ..Default::default()
            };
            let key = declaration(child, facet);
            if self.find(&RESPONSIBILITY, &key)?.is_some() {
                return Err(Error::Conflict);
            }
            let row = assignment_props(child, &assignment)?;
            self.save_against(&RESPONSIBILITY, &key, row, None)?;
        }
        Ok(())
    }

    /// Everything declared for one resource, at most one record per facet.
    fn declarations(&self, target: AssetRef) -> Result<Vec<Properties>> {
        self.find_by(
            &RESPONSIBILITY,
            &stored::ASSET_ID.indexed(),
            asset_key(target),
        )
    }

    pub(in crate::disk) fn retire_responsibility(&mut self, target: AssetRef) -> Result<()> {
        for row in self.declarations(target)? {
            self.remove_against(&RESPONSIBILITY, &string(&row, RESPONSIBILITY.key)?, &row)?;
        }
        Ok(())
    }

    /// Whether something would be lost with this resource that a correction does not
    /// carry over. An inherited declaration follows its relation, and who created a
    /// duplicate says nothing about the retained resource.
    pub(super) fn declares_responsibility(&self, target: AssetRef) -> Result<bool> {
        for row in self.declarations(target)? {
            if number(&row, FACET.name)? != Facet::Creator as u64
                && number(&row, MODE.name)? != Mode::Inherit as u64
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Lets the declarations inherited through a relation follow it to where a
    /// correction moved it.
    pub(super) fn rebind_responsibility(
        &mut self,
        context: &Context,
        before: &wire::Relation,
        after: &wire::Relation,
    ) -> Result<()> {
        for endpoint in [&before.from, &before.to].into_iter().flatten() {
            let target = parse_target(Some(endpoint))?;
            let prior = source(&before.relation_id, before.revision)?;
            for row in self.declarations(target)? {
                if prior
                    .iter()
                    .any(|(name, value)| row.get(name) != Some(value))
                {
                    continue;
                }
                let facet = Facet::try_from(number(&row, FACET.name)? as i32)
                    .map_err(|_| Error::Corrupt)?;
                let kind = number(&self.asset(target)?, "kind")? as i32;
                if !context.field(target, kind, field_name(facet)?, true) {
                    return Err(Error::Denied);
                }
                self.amend(
                    &RESPONSIBILITY,
                    &string(&row, RESPONSIBILITY.key)?,
                    &row,
                    source(&after.relation_id, after.revision)?,
                )?;
            }
        }
        Ok(())
    }
    fn responsibility_source(
        &self,
        child: AssetRef,
        relation: &wire::Relation,
        administrative: bool,
    ) -> Result<AssetRef> {
        let from = parse_target(relation.from.as_ref())?;
        let to = parse_target(relation.to.as_ref())?;
        let parent =
            match wire::RelationKind::try_from(relation.kind).map_err(|_| Error::Corrupt)? {
                wire::RelationKind::Contains | wire::RelationKind::HasPort if to == child => from,
                wire::RelationKind::Carries if to == child => from,
                wire::RelationKind::RunsOn if administrative && from == child => to,
                _ => return Err(Error::Invalid),
            };
        let parent_kind = wire::AssetKind::try_from(number(&self.asset(parent)?, "kind")? as i32)
            .map_err(|_| Error::Corrupt)?;
        let child_kind = wire::AssetKind::try_from(number(&self.asset(child)?, "kind")? as i32)
            .map_err(|_| Error::Corrupt)?;
        if !qualified(
            child,
            child_kind,
            parent,
            parent_kind,
            relation,
            administrative,
        )? {
            return Err(Error::Invalid);
        }
        Ok(parent)
    }
}
