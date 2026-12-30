use super::*;

mod childless;
mod found;
mod level;
mod owned;
mod paging;
mod unowned;

struct ContextWrite {
    target: AssetRef,
    prefix: Option<AssetRef>,
}

pub(super) fn prefix_title_context(query: &api::Query) -> bool {
    query.include_context
        && matches!(
            api::View::try_from(query.view),
            Ok(api::View::Overview | api::View::Network)
        )
        && (query.columns.is_empty() || query.columns.iter().any(|field| field == "name"))
        && !query.columns.iter().any(|field| field == "cidr")
}

pub(super) fn selected_export_query(selection: &api::ExportSelection) -> api::Query {
    let mut query = api::Query {
        columns: selection.columns.clone(),
        limit: MAX_PAGE as u32,
        include_context: selection.include_prefix_cidr,
        ..Default::default()
    };
    query.include_context = prefix_title_context(&query);
    query
}

#[derive(Default)]
struct RelationPage {
    relations: Vec<wire::Relation>,
    related: BTreeMap<AssetRef, Properties>,
    next: Option<String>,
}

/// What the caller needs to learn about one authorized selection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// A page and the exact size of the selection.
    Counted,
    /// The page after a shown resource, and whether anything follows it.
    Uncounted { after: Option<paging::Shown> },
    /// Whether the selection holds anything at all.
    Presence,
}

#[derive(Default)]
struct Selected {
    items: Vec<api::Item>,
    contexts: Vec<api::ItemContext>,
    topology: Option<api::NetworkTopology>,
    /// Continuation of a counted reading.
    next: Option<String>,
    /// Whether an uncounted reading continues.
    more: bool,
    /// Known only to a counted reading.
    total: Option<u64>,
    present: bool,
    revision: u64,
    root_paths: Vec<api::ResourcePath>,
    focus_path: Option<api::ResourcePath>,
}

impl Selected {
    fn counted(self) -> Result<api::Page> {
        Ok(api::Page {
            total: self.total.ok_or(Error::Corrupt)?,
            items: self.items,
            next: self.next,
            revision: self.revision,
            contexts: self.contexts,
            topology: self.topology,
            root_paths: self.root_paths,
            focus_path: self.focus_path,
        })
    }
}

fn parameter(values: &mut HashMap<String, Value>, value: Value) -> String {
    let name = format!("p{}", values.len());
    values.insert(name.clone(), value);
    format!("${name}")
}

// An empty kind list leaves that side unrestricted.
fn ownership_groups(
    reverse_only: Option<bool>,
    parent_kinds: &[wire::AssetKind],
    child_kinds: &[wire::AssetKind],
) -> BTreeMap<(i32, bool, i32), Vec<i32>> {
    use wire::AssetKind as K;
    let kinds = [
        K::Site,
        K::Location,
        K::Rack,
        K::Device,
        K::VirtualMachine,
        K::SoftwareInstallation,
        K::Service,
        K::Interface,
        K::AddressReference,
        K::Port,
        K::Storage,
        K::ProviderAccount,
        K::SoftwareProduct,
        K::SoftwareRelease,
        K::Workload,
        K::Container,
        K::PhysicalComponent,
        K::PhysicalPosition,
    ];
    let mut groups = BTreeMap::<(i32, bool, i32), Vec<i32>>::new();
    for parent in kinds {
        if !parent_kinds.is_empty() && !parent_kinds.contains(&parent) {
            continue;
        }
        for child in kinds {
            if !child_kinds.is_empty() && !child_kinds.contains(&child) {
                continue;
            }
            if let Some((relation, reverse)) = working::attachment(parent, child) {
                if reverse_only.is_some_and(|direction| direction != reverse) {
                    continue;
                }
                groups
                    .entry((relation as i32, reverse, parent as i32))
                    .or_default()
                    .push(child as i32);
            }
        }
    }
    groups
}

// Use the same typed ownership rules as creation; peer links never form levels.
pub(super) fn ownership_clause(
    reverse_only: Option<bool>,
    parent_kinds: &[wire::AssetKind],
    child_kinds: &[wire::AssetKind],
) -> String {
    let groups = ownership_groups(reverse_only, parent_kinds, child_kinds);
    let mut terms = Vec::new();
    // Both endpoints are the same for every rule in one direction. Checking
    // them inside every alternative repeats four identity comparisons per rule.
    for reverse in [true, false] {
        let mut rules = Vec::new();
        for (&(relation, direction, parent), children) in &groups {
            if direction == reverse {
                rules.push(format!(
                    "WHEN p.kind={parent} AND r.kind={relation} THEN a.kind IN {children:?}"
                ));
            }
        }
        if rules.is_empty() {
            continue;
        }
        let owner = if reverse {
            "r.to_asset=p.asset AND r.to_incarnation=p.incarnation AND r.asset=a.asset AND r.incarnation=a.incarnation"
        } else {
            "r.asset=p.asset AND r.incarnation=p.incarnation AND r.to_asset=a.asset AND r.to_incarnation=a.incarnation"
        };
        terms.push(format!(
            "({owner} AND (CASE {} ELSE false END))",
            rules.join(" ")
        ));
    }
    if terms.is_empty() {
        return "false".into();
    }
    format!("({})", terms.join(" OR "))
}

/// Follows the relations of the resource `key` that can express ownership in one direction,
/// and those of the `other` kinds, to its children or owners. Relations are chosen by kind
/// before their far ends are read: a rack holds thousands of devices but has one owner.
/// Owners are looked up only for kinds that can have one in this direction, so the
/// relations of those devices are not even read for the rack.
fn ownership_steps(children: bool, reverse: bool, other: &[wire::RelationKind]) -> [String; 2] {
    let (near, far) = if children { ("p", "a") } else { ("a", "p") };
    let (first, second) = if children == reverse {
        ("<-[:OmRelationTo]-", "<-[:OmRelationFrom]-")
    } else {
        ("-[:OmRelationFrom]->", "-[:OmRelationTo]->")
    };
    let groups = ownership_groups(Some(reverse), &[], &[]);
    let kinds: BTreeSet<_> = groups
        .keys()
        .map(|(relation, _, _)| *relation)
        .chain(other.iter().map(|kind| *kind as i32))
        .collect();
    let kinds = Vec::from_iter(kinds);
    let start = if children {
        format!("MATCH ({near}:OmRow {{key:key}})")
    } else {
        debug_assert!(other.is_empty(), "other relations lead only to children");
        let owned = Vec::from_iter(groups.values().flatten().collect::<BTreeSet<_>>());
        format!(
            "MATCH ({near}:OmRow {{key:key}}) WHERE {near}.kind IN {owned:?} WITH key, {near} MATCH ({near})"
        )
    };
    [
        format!(
            "{start}{first}(r:OmRow) WHERE r.parent='relations' AND r.kind IN {kinds:?} WITH key, {near}, r"
        ),
        format!("MATCH (r){second}({far}:OmRow)"),
    ]
}

pub(super) fn ownership_match(
    children: bool,
    reverse: bool,
    other: &[wire::RelationKind],
) -> String {
    ownership_steps(children, reverse, other).join(" ")
}

pub(super) fn browse_clause(
    context: &Context,
    values: &mut HashMap<String, Value>,
    reverse: Option<bool>,
    parent_kinds: &[wire::AssetKind],
    child_kinds: &[wire::AssetKind],
) -> String {
    format!(
        "r.parent='relations' AND p.parent='assets' AND p.key<>a.key AND p.adoption={} AND {} AND {} AND {}",
        wire::Adoption::Adopted as i32,
        visible_clause_for(context, Some("relations"), values, "p"),
        visible_clause_for(context, Some("relations"), values, "a"),
        ownership_clause(reverse, parent_kinds, child_kinds)
    )
}

pub(super) fn detail_page_fingerprint(
    context: &Context,
    working: &api::WorkingContext,
    target: AssetRef,
    domain: &str,
) -> String {
    query_fingerprint(
        &api::Query {
            roots: working.roots.clone(),
            focus: Some(target_wire(target)),
            search: format!("{domain}/{:?}", working.focus),
            ..Default::default()
        },
        context,
    )
}

pub(super) fn page_position<'a>(
    cursor: &'a str,
    revision: u64,
    fingerprint: &str,
    authority: u64,
) -> Result<&'a str> {
    if cursor.len() > 256 {
        return Err(Error::Invalid);
    }
    let mut parts = cursor.split(':');
    if parts.next().and_then(|s| s.parse::<u64>().ok()) != Some(revision)
        || parts.next() != Some(fingerprint)
        || parts.next().and_then(|s| s.parse::<u64>().ok()) != Some(authority)
    {
        return Err(Error::Expired);
    }
    let position = parts.next().ok_or(Error::Expired)?;
    if parts.next().is_some() {
        return Err(Error::Expired);
    }
    Ok(position)
}

impl Tx<'_> {
    fn relation_page(
        &self,
        context: &Context,
        target: AssetRef,
        working: &api::WorkingContext,
        cursor: Option<&str>,
    ) -> Result<RelationPage> {
        let revision = number(&self.root, "revision")?;
        let fingerprint = detail_page_fingerprint(context, working, target, "relations");
        let mut offset = 0;
        if let Some(cursor) = cursor {
            offset = page_position(cursor, revision, &fingerprint, context.authority_revision)?
                .parse::<u64>()
                .map_err(|_| Error::Invalid)?;
            if offset > 100_000 {
                return Err(Error::Limit);
            }
        }
        let mut values = HashMap::new();
        let permitted = visible_clause_for(context, Some("relations"), &mut values, "a");
        let local = if working.focus.is_some() {
            ownership_clause(None, &[], &[])
        } else {
            "true".into()
        };
        values.insert("key".into(), text(asset_key(target)));
        values.insert("offset".into(), int(offset)?);
        let mut rows=self.raw(&format!("MATCH (p:OmRow {{key:$key}})-[:OmRelationFrom|OmRelationTo]-(r:OmRow)-[:OmRelationFrom|OmRelationTo]-(a:OmRow) WHERE a.parent='assets' AND a.key<>p.key AND a.adoption={} AND {permitted} AND {local} RETURN DISTINCT properties(r) AS r, properties(a) AS a ORDER BY r.key SKIP $offset LIMIT 26",wire::Adoption::Adopted as i32),values)?;
        let next = if rows.len() > 25 {
            rows.truncate(25);
            Some(format!(
                "{revision}:{fingerprint}:{}:{}",
                context.authority_revision,
                offset + 25
            ))
        } else {
            None
        };
        let mut relations = Vec::new();
        let mut related = BTreeMap::new();
        for mut row in rows {
            let (Some(Value::Map(r)), Some(Value::Map(a))) = (row.remove("r"), row.remove("a"))
            else {
                return Err(Error::Corrupt);
            };
            related.insert(super::super::target(&a)?, a);
            relations.push(super::super::inventory::relation_projection(&r)?);
        }
        Ok(RelationPage {
            relations,
            related,
            next,
        })
    }
    pub(super) fn verify_owned_focus(
        &self,
        context: &Context,
        roots: &[wire::AssetRef],
        focus: AssetRef,
    ) -> Result<()> {
        let roots = roots
            .iter()
            .map(|r| parse_target(Some(r)).map(asset_key))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut seen = BTreeSet::new();
        let mut frontier = BTreeSet::from([asset_key(focus)]);
        while !frontier.is_empty() {
            if frontier.iter().any(|key| roots.contains(key)) {
                return Ok(());
            }
            let mut next = BTreeSet::new();
            for reverse in [false, true] {
                let mut values = HashMap::new();
                let owner = browse_clause(context, &mut values, Some(reverse), &[], &[]);
                values.insert(
                    "keys".into(),
                    Value::Array(frontier.iter().map(text).collect()),
                );
                let path = ownership_match(false, reverse, &[]);
                let rows = self.raw(&format!("UNWIND $keys AS key {path} WHERE {owner} RETURN DISTINCT p.key AS key LIMIT 1025"), values)?;
                for row in rows {
                    next.insert(string(&row, "key")?);
                }
                if next.len() > 1024 {
                    return Err(Error::Limit);
                }
            }
            seen.extend(frontier);
            frontier = next;
            frontier.retain(|key| !seen.contains(key));
            if seen.len() + frontier.len() > 1024 {
                return Err(Error::Limit);
            }
        }
        Err(Error::Denied)
    }

    // Expand the union of the selected subjects' ancestors once. Reverse links
    // propagate proven membership without rereading shared paths per subject.
    pub(super) fn owned_focuses(
        &self,
        context: &Context,
        roots: &[wire::AssetRef],
        focuses: &[AssetRef],
    ) -> Result<BTreeSet<AssetRef>> {
        if focuses.len() > MAX_BULK {
            return Err(Error::Limit);
        }
        let roots = roots
            .iter()
            .map(|r| parse_target(Some(r)).map(asset_key))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut owned = roots;
        let mut children = BTreeMap::<String, BTreeSet<String>>::new();
        let mut edge_count = 0usize;
        let mut seen = BTreeSet::new();
        let mut frontier = focuses
            .iter()
            .map(|focus| asset_key(*focus))
            .filter(|key| !owned.contains(key))
            .collect::<BTreeSet<_>>();
        while !frontier.is_empty() {
            let mut next = BTreeSet::new();
            for reverse in [false, true] {
                let mut values = HashMap::new();
                let owner = browse_clause(context, &mut values, Some(reverse), &[], &[]);
                values.insert(
                    "keys".into(),
                    Value::Array(frontier.iter().map(text).collect()),
                );
                let path = ownership_match(false, reverse, &[]);
                let rows=self.raw(&format!("UNWIND $keys AS key {path} WHERE {owner} RETURN DISTINCT p.key AS parent, a.key AS child LIMIT 1025"),values)?;
                for row in rows {
                    let parent = string(&row, "parent")?;
                    let child = string(&row, "child")?;
                    let edges = children.entry(parent.clone()).or_default();
                    if !edges.contains(&child) {
                        if edge_count == 1024 {
                            return Err(Error::Limit);
                        }
                        edges.insert(child);
                        edge_count += 1;
                    }
                    next.insert(parent);
                }
                if next.len() > 1024 {
                    return Err(Error::Limit);
                }
            }
            let mut proven = next
                .iter()
                .filter(|key| owned.contains(*key))
                .cloned()
                .collect::<Vec<_>>();
            while let Some(parent) = proven.pop() {
                if let Some(direct) = children.get(&parent) {
                    for child in direct {
                        if owned.insert(child.clone()) {
                            proven.push(child.clone());
                        }
                    }
                }
            }
            if focuses
                .iter()
                .all(|focus| owned.contains(&asset_key(*focus)))
            {
                break;
            }
            seen.extend(frontier);
            frontier = next;
            frontier.retain(|key| !seen.contains(key) && !owned.contains(key));
            if seen.len() + frontier.len() > 1024 {
                return Err(Error::Limit);
            }
        }
        Ok(focuses
            .iter()
            .copied()
            .filter(|focus| owned.contains(&asset_key(*focus)))
            .collect())
    }
}
fn scope_clause(scope: &Scope, values: &mut HashMap<String, Value>, alias: &str) -> String {
    match scope {
        Scope::All => "true".into(),
        Scope::Kinds(kinds) => format!(
            "{alias}.kind IN {}",
            parameter(
                values,
                Value::Array(kinds.iter().map(|k| Value::Int(*k as i32 as i64)).collect())
            )
        ),
        Scope::Targets(targets) => {
            let clauses: Vec<_> = targets
                .iter()
                .map(|t| {
                    format!(
                        "({alias}.key={} AND {alias}.incarnation={})",
                        parameter(values, text(asset_key(*t))),
                        parameter(values, text(t.incarnation.to_string()))
                    )
                })
                .collect();
            if clauses.is_empty() {
                "false".into()
            } else {
                format!("({})", clauses.join(" OR "))
            }
        }
    }
}
fn visible_clause(
    context: &Context,
    field: Option<&str>,
    values: &mut HashMap<String, Value>,
) -> String {
    visible_clause_for(context, field, values, "a")
}
pub(super) fn visible_clause_for(
    context: &Context,
    field: Option<&str>,
    values: &mut HashMap<String, Value>,
    alias: &str,
) -> String {
    let visible = visible_clause_raw(context, field, values, alias);
    if field != Some("name") || visible == "false" {
        return visible;
    }
    let address = visible_clause_raw(context, Some("address"), values, alias);
    if address == "true" {
        return visible;
    }
    format!(
        "({visible} AND ({alias}.kind<>{} OR {address}))",
        wire::AssetKind::AddressReference as i32
    )
}
pub(super) fn writable_clause_for(
    context: &Context,
    field: &str,
    values: &mut HashMap<String, Value>,
    alias: &str,
) -> String {
    let clauses: Vec<_> = context
        .grants
        .iter()
        .filter(|grant| grant.writable && grant.write.contains(field))
        .map(|grant| scope_clause(&grant.scope, values, alias))
        .collect();
    if clauses.is_empty() {
        "false".into()
    } else {
        format!("({})", clauses.join(" OR "))
    }
}
fn visible_clause_raw(
    context: &Context,
    field: Option<&str>,
    values: &mut HashMap<String, Value>,
    alias: &str,
) -> String {
    if context
        .grants
        .iter()
        .any(|g| field.is_none_or(|f| g.read.contains(f)) && matches!(g.scope, Scope::All))
    {
        return "true".into();
    }
    let clauses: Vec<_> = context
        .grants
        .iter()
        .filter(|g| field.is_none_or(|f| g.read.contains(f)))
        .map(|g| scope_clause(&g.scope, values, alias))
        .collect();
    if clauses.is_empty() {
        "false".into()
    } else {
        format!("({})", clauses.join(" OR "))
    }
}
pub(super) fn kind_for_view(view: api::View) -> &'static [wire::AssetKind] {
    use wire::AssetKind as K;
    match view {
        api::View::Overview => &[],
        api::View::Hardware => &[
            K::Device,
            K::PhysicalComponent,
            K::PhysicalPosition,
            K::Port,
            K::Cable,
            K::Rack,
            K::Site,
            K::Location,
            K::PowerFeed,
        ],
        api::View::Network => &[
            K::Interface,
            K::IpAddress,
            K::Prefix,
            K::Vlan,
            K::Vrf,
            K::AddressSpace,
            K::L2Domain,
            K::Port,
            K::Cable,
            K::Lag,
            K::AddressGroup,
            K::AddressReference,
        ],
        api::View::Virtualization => &[K::VirtualMachine, K::SoftwareInstallation, K::Cluster],
        api::View::Services => &[
            K::Service,
            K::SoftwareInstallation,
            K::Storage,
            K::Domain,
            K::ProviderAccount,
            K::SoftwareProduct,
            K::SoftwareRelease,
            K::Workload,
            K::Container,
        ],
    }
}
fn value_clause(
    value: &wire::Field,
    alias: &str,
    values: &mut HashMap<String, Value>,
) -> Result<String> {
    let (kind, column, value) = match value.value.as_ref().ok_or(Error::Invalid)? {
        field::Value::Text(s) => (1, "vtext", text(s)),
        field::Value::Integer(n) => (2, "vint", Value::Int(*n)),
        field::Value::Flag(b) => (3, "vflag", Value::Bool(*b)),
        field::Value::Clear(EXPLICIT_CLEAR) => return Ok(format!("{alias}.vtype=4")),
        _ => return Err(Error::Invalid),
    };
    Ok(format!(
        "{alias}.vtype={kind} AND {alias}.{column}={}",
        parameter(values, value)
    ))
}

impl Store {
    pub(super) fn workspace_query(
        &self,
        context: &Context,
        query: api::Query,
    ) -> Result<api::Page> {
        let selected = self.query_inventory(context, query, None, Reading::Counted)?;
        selected.counted()
    }

    /// Continues the same authorized selection without learning its size, which a wide
    /// navigator level would otherwise pay for on every page.
    pub(super) fn workspace_browse(
        &self,
        context: &Context,
        browse: api::Browse,
    ) -> Result<api::BrowsePage> {
        let query = browse.query.ok_or(Error::Invalid)?;
        let topology = query
            .network
            .as_ref()
            .is_some_and(|network| network.include_topology);
        if topology || query.cursor.is_some() {
            return Err(Error::Invalid);
        }
        let after = browse.after.map(paging::Shown::try_from).transpose()?;
        let selected = self.query_inventory(context, query, None, Reading::Uncounted { after })?;
        Ok(api::BrowsePage {
            items: selected.items,
            more: selected.more,
            revision: selected.revision,
            contexts: selected.contexts,
        })
    }

    pub(super) fn workspace_query_presence(
        &self,
        context: &Context,
        mut query: api::Query,
    ) -> Result<api::QueryPresence> {
        query.cursor = None;
        query.limit = 1;
        query.include_context = false;
        if let Some(network) = &mut query.network {
            network.include_topology = false;
            network.layout = None;
        }
        let selected = self.query_inventory(context, query, None, Reading::Presence)?;
        Ok(api::QueryPresence {
            present: selected.present,
            revision: selected.revision,
        })
    }

    pub(super) fn workspace_selected_export(
        &self,
        context: &Context,
        selection: &api::ExportSelection,
    ) -> Result<api::Page> {
        if selection.targets.is_empty() {
            return Err(Error::Invalid);
        }
        if selection.targets.len() > MAX_PAGE {
            return Err(Error::Limit);
        }
        let targets = selection
            .targets
            .iter()
            .map(|target| parse_target(Some(target)))
            .collect::<Result<BTreeSet<_>>>()?;
        if targets.len() != selection.targets.len() {
            return Err(Error::Invalid);
        }
        let query = selected_export_query(selection);
        let page = self
            .query_inventory(context, query, Some(&targets), Reading::Counted)?
            .counted()?;
        if selection
            .expected
            .is_some_and(|expected| page.revision != expected)
        {
            return Err(Error::Expired);
        }
        if page.total != targets.len() as u64 {
            return Err(Error::Denied);
        }
        if page.items.len() != targets.len() {
            return Err(Error::Limit);
        }
        for item in &page.items {
            if !targets.contains(&parse_target(item.target.as_ref())?) {
                return Err(Error::Denied);
            }
        }
        Ok(page)
    }

    fn query_inventory(
        &self,
        context: &Context,
        mut query: api::Query,
        exact: Option<&BTreeSet<AssetRef>>,
        reading: Reading,
    ) -> Result<Selected> {
        if query.search.len() > MAX_QUERY
            || query.roots.len() > 128
            || query.kinds.len() > 32
            || query.columns.len() > MAX_FIELDS
            || query.predicates.len() > 8
            || query.limit == 0
            || query.limit as usize > MAX_PAGE
        {
            return Err(Error::Invalid);
        }
        let view = api::View::try_from(query.view).map_err(|_| Error::Invalid)?;
        let include_topology = query
            .network
            .as_ref()
            .is_some_and(|network| network.include_topology);
        if include_topology && view != api::View::Network {
            return Err(Error::Invalid);
        }
        if let Some(network) = &mut query.network {
            network.layout = None;
        }
        if let Some(filter) = &query.responsibility {
            super::responsibility::validate_filter(filter)?;
        }
        let view_kinds = kind_for_view(view);
        if query.columns.is_empty() {
            query.columns.push("name".into());
        }
        // Definitions, membership and results belong to the same pinned revision.
        let tx = self.begin()?;
        let revision = number(&tx.root, "revision")?;
        let definitions = tx.workspace_definitions(context)?;
        for field in &query.columns {
            validate_column(field, &definitions)?;
        }
        let fingerprint = query_fingerprint(&query, context);
        let mut position = paging::Position::Offset(0);
        if let Some(cursor) = &query.cursor {
            position = page_position(cursor, revision, &fingerprint, context.authority_revision)?
                .parse()?;
        }
        let mut values = HashMap::new();
        let sort = match query.sort.as_str() {
            "" | "name" => format!(
                "CASE WHEN {} THEN a.name_sort ELSE a.asset END",
                visible_clause(context, Some("name"), &mut values)
            ),
            "kind" => "a.kind".into(),
            _ => return Err(Error::Invalid),
        };
        let mut clauses = vec![
            "a.parent='assets'".to_owned(),
            visible_clause(context, None, &mut values),
        ];
        if let Reading::Uncounted { after: Some(shown) } = reading {
            // Placed with the resource's own conditions, so that rows already shown
            // are dropped before any parent probe or join is paid for them.
            let boundary = paging::Boundary::read(&tx, context, shown, &sort, &values)?;
            clauses.push(boundary.clause(&sort, query.descending, &mut values));
        }
        let mut site_entry = None;
        let without_site = query
            .network
            .as_ref()
            .is_some_and(|network| network.unplaced);
        if let Some(network) = &query.network
            && !network.sites.is_empty()
        {
            if without_site {
                return Err(Error::Invalid);
            }
            tx.validate_sites(context, &network.sites)?;
            let members = tx.working_scope(context, &network.sites)?;
            let sites = parameter(
                &mut values,
                Value::Array(
                    members
                        .into_iter()
                        .map(|target| text(asset_key(target)))
                        .collect(),
                ),
            );
            clauses.push(format!("a.key IN {sites}"));
            site_entry = Some(sites);
        }
        if query.require_physical_read {
            clauses.push(visible_clause(context, Some("physical"), &mut values));
        }
        clauses.push(format!(
            "a.adoption={}",
            parameter(
                &mut values,
                Value::Int(wire::Adoption::Adopted as i32 as i64)
            )
        ));
        let mut entry = match exact {
            Some(targets) => {
                let keys = parameter(
                    &mut values,
                    Value::Array(
                        targets
                            .iter()
                            .map(|target| {
                                Value::Map(props([
                                    ("key", text(asset_key(*target))),
                                    ("incarnation", text(target.incarnation.to_string())),
                                ]))
                            })
                            .collect(),
                    ),
                );
                format!(
                    "UNWIND {keys} AS selected_ref MATCH (a:OmRow {{key:selected_ref.key}}) WHERE a.incarnation=selected_ref.incarnation"
                )
            }
            None => "MATCH (a:OmRow {parent:'assets'})".to_owned(),
        };
        let mut prefix_membership_entry = false;
        // Alternative entries sharing one tail. Those of a counted reading cannot overlap.
        let mut separate_entries = None;
        let mut owners = Vec::new();
        // A selection read whole that no further condition narrows.
        let mut whole = None;
        let mut bindings = vec!["a".to_owned()];
        let mut predicate_joins = Vec::new();
        let omit_host_local = query.omit_host_local
            && (view_kinds.is_empty()
                || view_kinds.iter().any(|kind| {
                    matches!(
                        kind,
                        wire::AssetKind::IpAddress | wire::AssetKind::AddressReference
                    )
                }))
            && (query.kinds.is_empty()
                || query.kinds.iter().any(|kind| {
                    [
                        wire::AssetKind::IpAddress as i32,
                        wire::AssetKind::AddressReference as i32,
                    ]
                    .contains(kind)
                }));
        // A page drops owned resources and host-local addresses after it is ordered, unless
        // a filter first collects its own candidates from the statement.
        let by_portions = matches!(reading, Reading::Uncounted { .. })
            && query.responsibility.is_none()
            && !without_site;
        let mut portions = paging::Portions {
            context,
            omit_host_local: omit_host_local && by_portions,
            level: None,
            parents: BTreeSet::new(),
        };
        let mut network_scope = false;
        if view == api::View::Virtualization && query.kinds.is_empty() {
            clauses.push(format!("a.kind<>{}", wire::AssetKind::Cluster as i32));
        }
        if !view_kinds.is_empty() {
            clauses.push(format!(
                "a.kind IN {}",
                parameter(
                    &mut values,
                    Value::Array(
                        view_kinds
                            .iter()
                            .map(|k| Value::Int(*k as i32 as i64))
                            .collect()
                    )
                )
            ));
        }
        if view == api::View::Virtualization {
            let role_visible = visible_clause(context, Some("virtualization_role"), &mut values);
            clauses.push(format!(
                "(a.kind<>{} OR (a.virtualization_role={} AND {role_visible}))",
                wire::AssetKind::SoftwareInstallation as i32,
                parameter(
                    &mut values,
                    text(api::VirtualizationRole::Hypervisor.as_str_name())
                )
            ));
        }
        if !query.kinds.is_empty() {
            for kind in &query.kinds {
                if wire::AssetKind::try_from(*kind)
                    .ok()
                    .filter(|k| *k != wire::AssetKind::Unspecified)
                    .is_none()
                {
                    return Err(Error::Invalid);
                }
            }
            clauses.push(format!(
                "a.kind IN {}",
                parameter(
                    &mut values,
                    Value::Array(
                        query
                            .kinds
                            .iter()
                            .map(|n| Value::Int((*n).into()))
                            .collect()
                    )
                )
            ));
        }
        let mut working = api::WorkingContext {
            roots: query.roots.clone(),
            focus: query.focus.clone(),
            expected: None,
        };
        if view == api::View::Network && !query.level_only && working.focus.is_some() {
            if !working.roots.is_empty() {
                // Validate the branch against the project, including IPAM containment.
                tx.selection(context, &working, false)?;
            }
            working.roots = working.focus.take().into_iter().collect();
        }
        let browse_roots: Vec<_> = working
            .focus
            .iter()
            .chain(working.roots.iter().filter(|_| working.focus.is_none()))
            .cloned()
            .collect();
        let mut level_only = query.level_only || working.focus.is_some();
        for root in &browse_roots {
            let root_target = parse_target(Some(root))?;
            let row = tx.visible_asset(context, root_target)?;
            let kind = i32::try_from(number(&row, "kind")?)
                .ok()
                .and_then(|kind| wire::AssetKind::try_from(kind).ok())
                .ok_or(Error::Corrupt)?;
            owners.push((root_target, kind));
            if [
                wire::AssetKind::AddressSpace as u64,
                wire::AssetKind::Prefix as u64,
                wire::AssetKind::L2Domain as u64,
            ]
            .contains(&number(&row, "kind")?)
            {
                // IPAM containment is an indexed namespace/range selection, not ownership.
                level_only = false;
            }
            if number(&row, "kind")? == wire::AssetKind::Prefix as u64 && query.focus.is_some() {
                if !working.roots.is_empty() {
                    tx.selection(context, &working, false)?;
                }
                working.roots = browse_roots.clone();
                working.focus = None;
            }
        }
        if level_only {
            if query.focus.is_some() && !query.roots.is_empty() {
                tx.selection(context, &working, false)?;
            }
            let child_kinds = if query.kinds.is_empty() {
                view_kinds.to_vec()
            } else {
                query
                    .kinds
                    .iter()
                    .map(|kind| wire::AssetKind::try_from(*kind).map_err(|_| Error::Invalid))
                    .collect::<Result<Vec<_>>>()?
            };
            if reading != Reading::Counted {
                // Neither a page nor an existence probe needs the whole level in the
                // application.
                let below = (by_portions
                    && !owners.is_empty()
                    && query.search.trim().is_empty()
                    && query.predicates.is_empty()
                    && !query.unplaced)
                    .then(|| owned::Owners::new(context, &owners, &child_kinds));
                if owners.is_empty() && by_portions {
                    portions.level = Some(paging::Level::Top(view, child_kinds));
                } else if let Some(below) = below
                    && tx.hold_most(&below)?
                {
                    portions.level = Some(paging::Level::Below(below));
                } else if owners.is_empty() {
                    predicate_joins.push(format!(" WITH a WHERE {}", clauses.join(" AND ")));
                    clauses.clear();
                    predicate_joins.extend(unowned::root_filters(
                        context,
                        &mut values,
                        view,
                        &child_kinds,
                    ));
                    clauses.push("a.parent='assets'".into());
                } else if query.responsibility.is_none() {
                    let sources = owned::child_sources(context, &mut values, &owners, &child_kinds);
                    if sources.is_empty() {
                        // Nothing can be below: start from no key rather than from every
                        // resource.
                        let keys = parameter(&mut values, Value::Array(Vec::new()));
                        entry =
                            format!("UNWIND {keys} AS level_key MATCH (a:OmRow {{key:level_key}})");
                    } else {
                        clauses.push(visible_clause(context, Some("relations"), &mut values));
                        separate_entries = Some(sources);
                    }
                } else {
                    // A responsibility filter requires a single population.
                    let keys = owners
                        .iter()
                        .map(|(target, _)| text(asset_key(*target)))
                        .collect();
                    let keys = parameter(&mut values, Value::Array(keys));
                    let kinds: Vec<_> = owners.iter().map(|(_, kind)| *kind).collect();
                    entry = format!(
                        "UNWIND {keys} AS root_key MATCH (p:OmRow {{key:root_key}})-[:OmRelationFrom|OmRelationTo]-(r:OmRow)-[:OmRelationFrom|OmRelationTo]-(a:OmRow)"
                    );
                    bindings.extend(["p".into(), "r".into()]);
                    clauses.push(browse_clause(
                        context,
                        &mut values,
                        None,
                        &kinds,
                        &child_kinds,
                    ));
                }
            } else {
                clauses.retain(|clause| clause != "true");
                let read = level::LevelRead {
                    context,
                    conditions: clauses.join(" AND "),
                    order: &sort,
                    values: &values,
                    omit_host_local,
                };
                let resources = if browse_roots.is_empty() {
                    if let Some(sites) = &site_entry {
                        entry =
                            format!("UNWIND {sites} AS site_key MATCH (a:OmRow {{key:site_key}})");
                    }
                    tx.unowned(&read, &entry, view, &child_kinds)?
                } else {
                    tx.owned(&read, &owners, &child_kinds)?
                };
                if query.search.trim().is_empty()
                    && query.predicates.is_empty()
                    && query.responsibility.is_none()
                    && !query.unplaced
                    && !without_site
                {
                    whole = Some(resources);
                } else {
                    // Every condition so far is settled by the selected keys.
                    let keys = resources
                        .iter()
                        .map(|resource| text(format!("asset/{}", resource.asset)))
                        .collect();
                    let keys = parameter(&mut values, Value::Array(keys));
                    entry = format!("UNWIND {keys} AS level_key MATCH (a:OmRow {{key:level_key}})");
                    clauses = vec!["a.parent='assets'".to_owned()];
                }
            }
        }
        let unscoped = api::WorkingContext::default();
        let mut selection = tx.selection(
            context,
            if level_only { &unscoped } else { &working },
            false,
        )?;
        if !level_only && working.focus.is_none() && !working.roots.is_empty() {
            selection.members = Some(tx.working_scope(context, &working.roots)?);
        }
        if let Some(roots) = &selection.members {
            let split_prefixes = query.responsibility.is_none()
                && !query.unplaced
                && !selection.networks.is_empty()
                && selection.networks.len() == roots.len()
                && selection.networks.iter().all(|scope| match scope {
                    working::NetworkScope::KnownPrefix(owner)
                    | working::NetworkScope::Prefix { owner, .. } => roots.contains(owner),
                    _ => false,
                });
            let narrow_prefixes = !selection.networks.is_empty()
                && selection.networks.len() == roots.len()
                && selection.networks.iter().all(|scope| matches!(scope, working::NetworkScope::KnownPrefix(owner) if roots.contains(owner)))
                && (query.level_only || query.focus.is_some() || (!query.kinds.is_empty() && !query.kinds.contains(&(wire::AssetKind::Prefix as i32))));
            if narrow_prefixes {
                prefix_membership_entry = true;
                let scopes = parameter(
                    &mut values,
                    Value::Array(
                        roots
                            .iter()
                            .map(|target| {
                                Value::Map(props([
                                    ("asset", text(target.asset.to_string())),
                                    ("incarnation", text(target.incarnation.to_string())),
                                ]))
                            })
                            .collect(),
                    ),
                );
                entry = format!(
                    "UNWIND {scopes} AS prefix_scope MATCH (membership:OmRow {{to_asset:prefix_scope.asset}}) WHERE membership.parent='relations' AND membership.kind={} AND membership.to_incarnation=prefix_scope.incarnation MATCH (a:OmRow {{key:'asset/'+membership.asset}}) WHERE a.incarnation=membership.incarnation WITH a",
                    wire::RelationKind::MemberOf as i32
                );
            }
            let mut selected = vec![format!(
                "a.key IN {}",
                parameter(
                    &mut values,
                    Value::Array(roots.iter().map(|t| text(asset_key(*t))).collect())
                )
            )];
            let mut networks = Vec::new();
            let mut candidate_networks = Vec::new();
            let namespace_visible = visible_clause(context, Some("address_space"), &mut values);
            for scope in &selection.networks {
                use working::NetworkScope as N;
                if let N::KnownPrefix(owner) | N::Prefix { owner, .. } = scope {
                    let member_visible = visible_clause(context, Some("relations"), &mut values);
                    if narrow_prefixes || split_prefixes {
                        selected.push(format!(
                            "(a.kind={} AND {member_visible})",
                            wire::AssetKind::AddressReference as i32
                        ));
                    } else {
                        let owner_id = parameter(&mut values, text(owner.asset.to_string()));
                        let owner_inc = parameter(&mut values, text(owner.incarnation.to_string()));
                        selected.push(format!("(a.kind={} AND {member_visible} AND EXISTS {{ MATCH (membership:OmRow {{asset:a.asset}}) WHERE membership.parent='relations' AND membership.kind={} AND membership.incarnation=a.incarnation AND membership.to_asset={owner_id} AND membership.to_incarnation={owner_inc} }})", wire::AssetKind::AddressReference as i32, wire::RelationKind::MemberOf as i32));
                    }
                }
                let space = match scope {
                    N::Space(space) | N::Prefix { space, .. } => *space,
                    N::KnownPrefix(_) => continue,
                    N::Link(link) => {
                        network_scope = true;
                        let visible = visible_clause(context, Some("link_scope"), &mut values);
                        let link = parameter(&mut values, text(network::identity(*link)));
                        selected.push(format!(
                            "(a.kind={} AND {visible} AND ns.link_scope={link})",
                            wire::AssetKind::Vlan as i32
                        ));
                        continue;
                    }
                };
                let namespace = format!(
                    "ns.address_space={}",
                    parameter(&mut values, text(network::identity(space)))
                );
                let mut terms = vec![namespace.clone()];
                let mut candidate_terms = vec![namespace];
                if let N::Prefix { block, link, .. } = scope {
                    terms.push(visible_clause(context, Some("cidr"), &mut values));
                    let range = format!(
                        "ns.ip_order>={} AND ns.ip_order<={}",
                        parameter(&mut values, text(network::address_order(block.network()))),
                        parameter(&mut values, text(network::address_order(block.broadcast())))
                    );
                    terms.push(range.clone());
                    candidate_terms.push(range);
                    terms.push(format!(
                        "(a.kind<>{} OR ns.prefix_len>={})",
                        wire::AssetKind::Prefix as i32,
                        block.prefix_len()
                    ));
                    if let Some(link) = link {
                        terms.push(visible_clause(context, Some("link_scope"), &mut values));
                        let link = format!(
                            "ns.link_scope={}",
                            parameter(&mut values, text(network::identity(*link)))
                        );
                        terms.push(link.clone());
                        candidate_terms.push(link);
                    }
                }
                networks.push(format!("({})", terms.join(" AND ")));
                candidate_networks.push(format!("({})", candidate_terms.join(" AND ")));
            }
            if split_prefixes && !narrow_prefixes {
                // Disjoint kinds permit exact summed counts and bounded sorted-page merging.
                // Start from indexed membership or network records, not all inventory assets.
                prefix_membership_entry = true;
                let scopes = parameter(
                    &mut values,
                    Value::Array(
                        roots
                            .iter()
                            .map(|target| {
                                Value::Map(props([
                                    ("asset", text(target.asset.to_string())),
                                    ("incarnation", text(target.incarnation.to_string())),
                                ]))
                            })
                            .collect(),
                    ),
                );
                let keys = parameter(
                    &mut values,
                    Value::Array(
                        roots
                            .iter()
                            .map(|target| {
                                text(format!("network/{}/{}", target.asset, target.incarnation))
                            })
                            .collect(),
                    ),
                );
                let members = format!(
                    "UNWIND {scopes} AS prefix_scope MATCH (membership:OmRow {{to_asset:prefix_scope.asset}}) WHERE membership.parent='relations' AND membership.kind={} AND membership.to_incarnation=prefix_scope.incarnation MATCH (a:OmRow {{key:'asset/'+membership.asset}}) WHERE a.incarnation=membership.incarnation AND a.kind={} OPTIONAL MATCH (ns:OmRow {{key:'network/'+a.asset+'/'+a.incarnation}}) WITH a, ns",
                    wire::RelationKind::MemberOf as i32,
                    wire::AssetKind::AddressReference as i32
                );
                let network_entry = if candidate_networks.is_empty() {
                    format!("UNWIND {keys} AS prefix_key MATCH (ns:OmRow {{key:prefix_key}})")
                } else {
                    format!(
                        "MATCH (ns:OmRow {{parent:'networks'}}) WHERE ns.key IN {keys} OR ({})",
                        candidate_networks.join(" OR ")
                    )
                };
                let allocations = format!(
                    "{network_entry} MATCH (a:OmRow {{key:'asset/'+ns.asset}}) WHERE a.incarnation=ns.incarnation AND a.kind IN [{},{}] WITH a, ns",
                    wire::AssetKind::Prefix as i32,
                    wire::AssetKind::IpAddress as i32
                );
                let allows = |kind| {
                    (view_kinds.is_empty() || view_kinds.contains(&kind))
                        && (query.kinds.is_empty() || query.kinds.contains(&(kind as i32)))
                };
                let want_members = allows(wire::AssetKind::AddressReference);
                let want_allocations =
                    allows(wire::AssetKind::Prefix) || allows(wire::AssetKind::IpAddress);
                separate_entries = Some(if want_allocations {
                    if want_members {
                        vec![members, allocations]
                    } else {
                        vec![allocations]
                    }
                } else {
                    vec![members]
                });
                bindings.push("ns".into());
            }
            if !networks.is_empty() {
                network_scope = true;
                selected.push(format!(
                    "(a.kind IN [{},{}] AND {namespace_visible} AND ({}))",
                    wire::AssetKind::IpAddress as i32,
                    wire::AssetKind::Prefix as i32,
                    networks.join(" OR ")
                ));
            }
            clauses.push(format!("({})", selected.join(" OR ")));
            if query.level_only || query.focus.is_some() {
                let excluded = parameter(
                    &mut values,
                    Value::Array(
                        browse_roots
                            .iter()
                            .map(|root| parse_target(Some(root)).map(|t| text(asset_key(t))))
                            .collect::<Result<_>>()?,
                    ),
                );
                clauses.push(format!("NOT a.key IN {excluded}"));
            }
        }
        let term = query.search.trim().to_lowercase();
        // Only counted lists use the complete set of text matches.
        let text_only = reading == Reading::Counted
            && !term.is_empty()
            && term.parse::<AssetId>().is_err()
            && term.parse::<std::net::IpAddr>().is_err()
            && !level_only
            && !prefix_membership_entry
            && !network_scope
            && query.predicates.is_empty()
            && query.responsibility.is_none()
            && !query.unplaced
            && !without_site;
        if omit_host_local
            && !portions.omit_host_local
            && (!level_only || reading != Reading::Counted)
            && !text_only
        {
            predicate_joins.push(" OPTIONAL MATCH (local_ip:OmRow) WHERE local_ip.key='network/'+a.asset+'/'+a.incarnation".into());
            bindings.push("local_ip".into());
            clauses.push(format!(
                "(NOT (a.kind IN [{},{}]) OR NOT ({}))",
                wire::AssetKind::AddressReference as i32,
                wire::AssetKind::IpAddress as i32,
                level::host_local_clause("local_ip")
            ));
        }
        if !term.is_empty() {
            if term.parse::<AssetId>().is_ok() {
                clauses.push(format!("a.asset={}", parameter(&mut values, text(&term))));
            } else if let Ok(ip) = term.parse::<std::net::IpAddr>() {
                let literal = parameter(&mut values, text(ip.to_string()));
                let cidr = parameter(&mut values, text(format!("{ip}/")));
                if level_only || prefix_membership_entry {
                    predicate_joins.push(
                        " MATCH (ip:OmRow {key:'network/'+a.asset+'/'+a.incarnation})".into(),
                    );
                    clauses.push(format!(
                        "(ip.cidr STARTS WITH {cidr} OR ip.address={literal})"
                    ));
                } else {
                    entry = format!(
                        "MATCH (ip:OmRow {{parent:'networks'}}) WHERE ip.cidr STARTS WITH {cidr} OR ip.address={literal} MATCH (a:OmRow) WHERE a.key='asset/'+ip.asset"
                    );
                }
                clauses.push("ip.incarnation=a.incarnation".into());
                bindings.push("ip".into());
                let canonical = visible_clause(context, Some("cidr"), &mut values);
                let reference = visible_clause(context, Some("address"), &mut values);
                clauses.push(format!(
                    "((a.kind={} AND {reference}) OR (a.kind<>{} AND {canonical}))",
                    wire::AssetKind::AddressReference as i32,
                    wire::AssetKind::AddressReference as i32
                ));
            } else {
                let mut searchable = vec![
                    "name".to_owned(),
                    "description".to_owned(),
                    "serial".to_owned(),
                    "dns_name".to_owned(),
                ];
                searchable.extend(
                    definitions
                        .iter()
                        .filter(|d| d.searchable && !d.retired)
                        .map(|d| d.id.clone()),
                );
                let mut value_matches = vec![format!(
                    "(CASE WHEN s.vtype=1 THEN toLower(s.vtext) CONTAINS {} ELSE false END)",
                    parameter(&mut values, text(&term))
                )];
                if let Ok(integer) = term.parse::<i64>() {
                    value_matches.push(format!(
                        "(CASE WHEN s.vtype=2 THEN s.vint={} ELSE false END)",
                        parameter(&mut values, Value::Int(integer))
                    ));
                }
                if term == "true" || term == "false" {
                    value_matches.push(format!(
                        "(CASE WHEN s.vtype=3 THEN s.vflag={} ELSE false END)",
                        parameter(&mut values, Value::Bool(term == "true"))
                    ));
                }
                let fields = parameter(&mut values, strings(&searchable));
                let matches = value_matches.join(" OR ");
                let matching = format!(
                    "MATCH (s:OmRow {{layer:'intent'}}) WHERE s.field IN {fields} AND ({matches})"
                );
                if text_only {
                    clauses.retain(|clause| clause != "true");
                    let read = level::LevelRead {
                        context,
                        conditions: clauses.join(" AND "),
                        order: &sort,
                        values: &values,
                        omit_host_local,
                    };
                    whole = Some(tx.found(&read, &matching)?);
                }
                if level_only || prefix_membership_entry {
                    predicate_joins.push(format!(" MATCH (s:OmRow {{parent:a.key}}) WHERE s.layer='intent' AND s.field IN {fields} AND ({matches})"));
                } else {
                    entry = format!("{matching} MATCH (a:OmRow) WHERE a.key=s.parent");
                }
                bindings.push("s".into());
                let search_scopes: Vec<_> = searchable
                    .iter()
                    .filter_map(|f| {
                        let allowed = visible_clause(context, Some(f), &mut values);
                        if allowed == "false" {
                            return None;
                        }
                        let field = format!("s.field={}", parameter(&mut values, text(f)));
                        Some(if allowed == "true" {
                            field
                        } else {
                            format!("({field} AND {allowed})")
                        })
                    })
                    .collect();
                clauses.push(if search_scopes.is_empty() {
                    "false".into()
                } else {
                    format!("({})", search_scopes.join(" OR "))
                });
            }
        }
        if network_scope && separate_entries.is_none() {
            predicate_joins.push(format!(" WITH {}, 'network/'+a.asset+'/'+a.incarnation AS scope_key OPTIONAL MATCH (ns:OmRow) WHERE ns.key=scope_key",bindings.join(", ")));
            bindings.push("ns".into());
        }
        if query.unplaced {
            predicate_joins.push(format!(
                " WITH {} WHERE {}",
                bindings.join(", "),
                clauses.join(" AND ")
            ));
            clauses.clear();
            // Preserve search and namespace bindings before the indexed placement probes.
            for (path, kinds, flag) in [
                (
                    "(probe:OmRow {key:a.key})-[:OmRelationFrom]->(placement:OmRow)",
                    &[wire::RelationKind::InstalledIn as i32][..],
                    "installed",
                ),
                (
                    "(probe:OmRow {key:a.key})<-[:OmRelationTo]-(placement:OmRow)",
                    &[
                        wire::RelationKind::Contains as i32,
                        wire::RelationKind::HasPort as i32,
                    ][..],
                    "contained",
                ),
            ] {
                predicate_joins.push(format!(" OPTIONAL MATCH {path} WHERE placement.kind IN {kinds:?} WITH {}, placement IS NOT NULL AS {flag}", bindings.join(", ")));
                bindings.push(flag.into());
                clauses.push(format!("NOT {flag}"));
            }
        }
        // Separate MATCH clauses make the key equality an indexed correlated
        // lookup. A comma-separated pattern materializes a Cartesian product.
        for (index, predicate) in query.predicates.iter().enumerate() {
            validate_predicate(predicate, &definitions)?;
            if predicate.field == "name"
                && let Some(field::Value::Text(name)) = predicate
                    .value
                    .as_ref()
                    .and_then(|value| value.value.as_ref())
            {
                // Display/sort names already live on the root, including derived
                // address labels that have no intent/name row.
                clauses.push(visible_clause(context, Some("name"), &mut values));
                clauses.push(format!("a.name={}", parameter(&mut values, text(name))));
                continue;
            }
            let alias = format!("f{index}");
            let network = network_column(&predicate.field);
            let lookup = if network {
                format!(
                    "CASE WHEN a.kind={} THEN 'group/'+a.asset+'/'+a.incarnation ELSE 'network/'+a.asset+'/'+a.incarnation END",
                    wire::AssetKind::AddressGroup as i32
                )
            } else {
                format!(
                    "a.key+'/intent/'+{}",
                    parameter(&mut values, text(&predicate.field))
                )
            };
            // Bind conditional keys before point MATCH so every branch uses
            // the same correlated indexed access path.
            if network {
                predicate_joins.push(format!(" WITH {}, {lookup} AS nk{index} MATCH ({alias}:OmRow) WHERE {alias}.key=nk{index}", bindings.join(", ")));
            } else {
                predicate_joins.push(format!(" MATCH ({alias}:OmRow) WHERE {alias}.key={lookup}"));
            }
            bindings.push(alias.clone());
            let value_alias = if predicate.field == "vrid" {
                let group_alias = format!("g{index}");
                let root_alias = format!("ga{index}");
                predicate_joins.push(format!(" WITH {}, CASE WHEN a.kind={} THEN {alias}.key ELSE 'group/'+{alias}.group END AS gk{index} MATCH ({group_alias}:OmRow) WHERE {group_alias}.key=gk{index} MATCH ({root_alias}:OmRow) WHERE {root_alias}.key='asset/'+{group_alias}.asset", bindings.join(", "), wire::AssetKind::AddressGroup as i32));
                bindings.extend([group_alias.clone(), root_alias.clone()]);
                clauses.push(format!("{root_alias}.incarnation={group_alias}.incarnation AND {root_alias}.adoption={}", wire::Adoption::Adopted as i32));
                clauses.push(visible_clause_for(
                    context,
                    Some("vrid"),
                    &mut values,
                    &root_alias,
                ));
                group_alias
            } else {
                alias.clone()
            };
            clauses.push(visible_clause(context, Some(&predicate.field), &mut values));
            let value = predicate.value.as_ref().ok_or(Error::Invalid)?;
            if network {
                let operand = match value.value.as_ref() {
                    Some(field::Value::Text(s)) => text(s),
                    Some(field::Value::Integer(n)) => Value::Int(*n),
                    _ => return Err(Error::Invalid),
                };
                clauses.push(format!(
                    "{value_alias}.{}={}",
                    predicate.field,
                    parameter(&mut values, operand)
                ));
            } else {
                clauses.push(format!("{alias}.layer='intent'"));
                clauses.push(value_clause(value, &alias, &mut values)?);
            }
        }
        if let Some(filter) = &query.responsibility {
            let keys = if query.roots.is_empty()
                && query.focus.is_none()
                && query.search.trim().is_empty()
                && query.predicates.is_empty()
                && query.kinds.is_empty()
                && view == api::View::Overview
            {
                tx.responsibility_filter(context, filter)?
            } else {
                let scoped = format!(
                    "{entry}{} WITH {} WHERE {} RETURN DISTINCT {{asset:a.asset,incarnation:a.incarnation,kind:a.kind,adoption:a.adoption}} AS p LIMIT 4097",
                    predicate_joins.join(""),
                    bindings.join(", "),
                    clauses.join(" AND ")
                );
                let rows = tx.query(&scoped, Some(values.clone()))?;
                tx.responsibility_filter_rows(context, filter, rows)?
            };
            let keys = parameter(
                &mut values,
                Value::Array(keys.into_iter().map(text).collect()),
            );
            if entry == "MATCH (a:OmRow {parent:'assets'})" {
                entry = format!(
                    "UNWIND {keys} AS responsibility_key MATCH (a:OmRow {{key:responsibility_key}})"
                );
            } else {
                clauses.push(format!("a.key IN {keys}"));
            }
        }
        if let Some(keys) = site_entry
            && entry == "MATCH (a:OmRow {parent:'assets'})"
        {
            entry = format!("UNWIND {keys} AS site_key MATCH (a:OmRow {{key:site_key}})");
        }
        clauses.retain(|clause| clause != "true");
        let tail = format!(
            "{} WITH {} WHERE {}",
            predicate_joins.join(""),
            bindings.join(", "),
            clauses.join(" AND ")
        );
        let mut bases = match separate_entries {
            Some(entries) => entries
                .into_iter()
                .map(|entry| format!("{entry}{tail}"))
                .collect::<Vec<_>>(),
            None => vec![format!("{entry}{tail}")],
        };
        if without_site {
            let keys = tx.unplaced_candidates(context, &bases, &values)?;
            let keys = parameter(
                &mut values,
                Value::Array(keys.into_iter().map(text).collect()),
            );
            for base in &mut bases {
                base.push_str(&format!(" AND a.key IN {keys}"));
            }
        }
        if reading == Reading::Presence {
            let mut present = false;
            for base in &bases {
                if !tx
                    .raw(
                        &format!("{base} RETURN a.key AS key LIMIT 1"),
                        values.clone(),
                    )?
                    .is_empty()
                {
                    present = true;
                    break;
                }
            }
            tx.commit()?;
            return Ok(Selected {
                present,
                revision,
                ..Default::default()
            });
        }
        let limit = query.limit;
        let selected = if let Some(whole) = &whole {
            paging::select_whole(whole, query.descending, limit, position)?
        } else if matches!(reading, Reading::Uncounted { .. }) {
            paging::select_following(
                &tx,
                &bases,
                values,
                &sort,
                query.descending,
                limit,
                &mut portions,
            )?
        } else {
            paging::select(
                &tx,
                &bases,
                values,
                &sort,
                query.descending,
                limit,
                position,
            )?
        };
        let total = selected.total();
        let keys: Vec<_> = selected
            .rows
            .iter()
            .map(|p| string(p, "key").map(text))
            .collect::<Result<_>>()?;
        let fetched = tx.query(
            "UNWIND $keys AS key MATCH (a:OmRow) WHERE a.key=key RETURN properties(a) AS p LIMIT $ceiling",
            params([("keys", Value::Array(keys.clone())), ("ceiling", Value::Int((MAX_PAGE + 1) as i64))]),
        )?;
        let mut by_key = fetched
            .into_iter()
            .map(|row| Ok((string(&row, "key")?, row)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let rows = selected
            .rows
            .iter()
            .map(|item| by_key.remove(&string(item, "key")?).ok_or(Error::Corrupt))
            .collect::<Result<Vec<_>>>()?;
        let fields = tx.query("UNWIND $keys AS owner UNWIND $fields AS name MATCH (f:OmRow) WHERE f.key=owner+'/intent/'+name RETURN properties(f) AS p LIMIT $ceiling", params([
            ("keys", Value::Array(keys)), ("fields", strings(&query.columns)),
            ("ceiling", Value::Int((MAX_PAGE * MAX_FIELDS + 1) as i64)),
        ]))?;
        if fields.len() > MAX_PAGE * MAX_FIELDS {
            return Err(Error::Limit);
        }
        let owners = rows
            .iter()
            .map(|row| {
                let key = row
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or(Error::Corrupt)?;
                Ok((key, (target(row)?, number(row, "kind")? as i32)))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut grouped: BTreeMap<String, Vec<wire::Field>> = BTreeMap::new();
        for f in &fields {
            let key = f
                .get("parent")
                .and_then(Value::as_str)
                .ok_or(Error::Corrupt)?;
            let (owner, kind) = owners.get(key).ok_or(Error::Corrupt)?;
            let name = f
                .get("field")
                .and_then(Value::as_str)
                .ok_or(Error::Corrupt)?;
            if !context.field(*owner, *kind, name, false) {
                continue;
            }
            grouped
                .entry(key.to_owned())
                .or_default()
                .push(super::super::inventory::read_field(f)?);
        }
        let network_keys = rows
            .iter()
            .map(|p| {
                target(p).and_then(|t| {
                    Ok(text(format!(
                        "{}/{}",
                        if number(p, "kind")? == wire::AssetKind::AddressGroup as u64 {
                            "group"
                        } else {
                            "network"
                        },
                        network::identity(t)
                    )))
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let networks = tx.query(
            "UNWIND $keys AS key MATCH (n:OmRow) WHERE n.key=key RETURN properties(n) AS p LIMIT $ceiling",
            params([("keys", Value::Array(network_keys)), ("ceiling", Value::Int((MAX_PAGE + 1) as i64))]),
        )?;
        let mut group_metadata = BTreeMap::new();
        if query.columns.iter().any(|field| field == "vrid") {
            let group_refs = networks
                .iter()
                .map(network::groups::group_of)
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .filter(|t| {
                    context.readable(*t, wire::AssetKind::AddressGroup as i32)
                        && context.field(*t, wire::AssetKind::AddressGroup as i32, "vrid", false)
                })
                .map(|t| text(network::identity(t)))
                .collect::<Vec<_>>();
            if !group_refs.is_empty() {
                let settings = tx.query("UNWIND $groups AS selected MATCH (g:OmRow) WHERE g.key='group/'+selected MATCH (a:OmRow) WHERE a.key='asset/'+g.asset WITH a,g WHERE a.incarnation=g.incarnation AND a.adoption=$adopted RETURN properties(g) AS p LIMIT $ceiling", params([("groups", Value::Array(group_refs)), ("adopted", Value::Int(wire::Adoption::Adopted as i32 as i64)), ("ceiling", Value::Int((MAX_PAGE + 1) as i64))]))?;
                for row in settings {
                    group_metadata.insert(target(&row)?, row);
                }
            }
        }
        let mut prefix_cidrs = BTreeMap::new();
        let prefix_context = prefix_title_context(&query);
        for row in &networks {
            let owner = target(row)?;
            let key = asset_key(owner);
            let mut values = addresses::visible_projection(context, row, &query.columns)?;
            if query.columns.iter().any(|field| field == "vrid")
                && let Some(group) = network::groups::group_of(row)?
                && let Some(settings) = group_metadata.get(&group)
            {
                values.extend(network::projection(settings, &["vrid".into()])?);
            }
            if let Some((_, kind)) = owners.get(key.as_str()) {
                // The typed row is already loaded; title context consumes no metadata-column slot.
                if prefix_context
                    && *kind == wire::AssetKind::Prefix as i32
                    && context.field(owner, *kind, "cidr", false)
                {
                    prefix_cidrs.insert(owner, string(row, "cidr")?);
                }
                for value in values {
                    if context.field(owner, *kind, &value.name, false) {
                        let fields = grouped.entry(key.clone()).or_default();
                        if !fields.iter().any(|field| field.name == value.name) {
                            fields.push(value);
                        }
                    }
                }
            }
        }
        let mut items = Vec::with_capacity(rows.len());
        for row in &rows {
            let target = target(row)?;
            let kind = number(row, "kind")? as i32;
            let key = row
                .get("key")
                .and_then(Value::as_str)
                .ok_or(Error::Corrupt)?;
            let fields = grouped.remove(key).unwrap_or_default();
            items.push(api::Item {
                target: Some(target_wire(target)),
                kind,
                revision: number(row, "revision")?,
                fields,
            });
        }
        let mut contexts = if query.include_context && exact.is_some() {
            // Exact exports need only the prefix title, not containment or workload context.
            items
                .iter()
                .map(|item| api::ItemContext {
                    target: item.target.clone(),
                    ..Default::default()
                })
                .collect()
        } else if query.include_context {
            let mut hints = tx.item_contexts(context, &rows, &query)?;
            tx.workload_ownership(context, &rows, &mut hints)?;
            if matches!(reading, Reading::Uncounted { .. }) {
                let childless = tx.childless(context, &rows, &portions.parents)?;
                for hint in &mut hints {
                    hint.childless = childless.contains(&parse_target(hint.target.as_ref())?);
                }
            }
            hints
        } else {
            Vec::new()
        };
        for hint in &mut contexts {
            hint.prefix_cidr = prefix_cidrs.remove(&parse_target(hint.target.as_ref())?);
        }
        // Reserve the longest continuation and the Reply envelope once. Each
        // item/context is measured without encoding or copying its field payload.
        let mut page = api::Page {
            total: total.unwrap_or_default(),
            revision,
            ..Default::default()
        };
        let cursor_bytes = 2 * 20 + 3 + fingerprint.len() + paging::MAX_POSITION_BYTES;
        let envelope =
            1 + prost::length_delimiter_len(MAX_REPLY_BYTES) + if include_topology { 8 } else { 0 };
        let row_bytes = |index: usize, item: &api::Item| -> Result<usize> {
            let mut addition = delimited_bytes(item.encoded_len());
            if query.include_context {
                addition +=
                    delimited_bytes(contexts.get(index).ok_or(Error::Corrupt)?.encoded_len());
            }
            Ok(addition)
        };
        // A table path must fit even on an empty page and leave room to advance
        // on a nonempty one. A navigator level already hangs on its own row.
        if query.include_context && exact.is_none() && total.is_some() {
            let first = items
                .first()
                .map(|item| row_bytes(0, item))
                .transpose()?
                .unwrap_or(0);
            let budget = MAX_REPLY_BYTES
                .checked_sub(envelope + page.encoded_len() + delimited_bytes(cursor_bytes) + first)
                .ok_or(Error::Limit)?;
            (page.root_paths, page.focus_path) = tx.requested_paths(context, &query, budget)?;
        }
        let mut bytes = page.encoded_len() + delimited_bytes(cursor_bytes);
        let mut emitted = 0;
        for (index, item) in items.iter().enumerate() {
            let addition = row_bytes(index, item)?;
            if bytes + addition > MAX_REPLY_BYTES - envelope {
                break;
            }
            bytes += addition;
            emitted += 1;
        }
        if emitted == 0 && !items.is_empty() {
            return Err(Error::Limit);
        }
        items.truncate(emitted);
        if query.include_context {
            contexts.truncate(emitted);
        }
        let topology = if include_topology {
            Some(tx.network_topology(context, &items, MAX_REPLY_BYTES - envelope - bytes)?)
        } else {
            None
        };
        tx.commit()?;
        Ok(Selected {
            present: !items.is_empty(),
            more: selected.more(emitted),
            next: selected.advance(emitted)?.map(|position| {
                format!(
                    "{revision}:{fingerprint}:{}:{position}",
                    context.authority_revision
                )
            }),
            items,
            contexts,
            topology,
            total,
            revision,
            root_paths: page.root_paths,
            focus_path: page.focus_path,
        })
    }

    pub(super) fn workspace_read(
        &self,
        context: &Context,
        read: api::Read,
        working: &api::WorkingContext,
    ) -> Result<api::Detail> {
        let target = parse_target(read.target.as_ref())?;
        if read.accepted_field.is_some()
            && (read.network_cursor.is_some() || read.relations_cursor.is_some())
        {
            return Err(Error::Invalid);
        }
        if read.power_inputs
            && (read.accepted_field.is_some()
                || read.network_cursor.is_some()
                || read.relations_cursor.is_some())
        {
            return Err(Error::Invalid);
        }
        let tx = self.begin()?;
        let basis = number(&tx.root, "revision")?;
        let selection = tx.selection(context, working, false)?;
        selection.contains(target, &tx)?;
        if read.network_cursor.is_some() {
            if read.relations_cursor.is_some() {
                return Err(Error::Invalid);
            }
            let row = tx.visible_asset(context, target)?;
            let mut detail = api::Detail {
                revision: basis,
                ..Default::default()
            };
            tx.read_network_page(
                context,
                target,
                number(&row, "kind")? as i32,
                working,
                read.network_cursor.as_deref(),
                &mut detail,
            )?;
            tx.commit()?;
            return Ok(detail);
        }
        let row = tx.visible_asset(context, target)?;
        let kind = number(&row, "kind")? as i32;
        if read.power_inputs {
            let detail = api::Detail {
                power_inputs: Some(tx.power_inputs(context, target, kind)?),
                revision: basis,
                ..Default::default()
            };
            tx.commit()?;
            return Ok(detail);
        }
        if let Some(name) = read.accepted_field.as_deref() {
            if name.is_empty() || name.len() > 64 || kind != wire::AssetKind::Device as i32 {
                return Err(Error::Invalid);
            }
            if !context.field(target, kind, name, false) {
                return Err(Error::Denied);
            }
            let mut fields = Vec::with_capacity(2);
            if let Some(value) = tx.get(&format!("{}/intent/{name}", asset_key(target)))? {
                fields.push(inventory::read_field(&value)?);
            }
            if name != "name"
                && context.field(target, kind, "name", false)
                && let Some(value) = row.get("name").and_then(Value::as_str)
            {
                fields.push(wire::Field {
                    name: "name".into(),
                    value: Some(field::Value::Text(value.into())),
                });
            }
            let detail = api::Detail {
                item: Some(api::Item {
                    target: Some(target_wire(target)),
                    kind,
                    revision: number(&row, "revision")?,
                    fields,
                }),
                revision: basis,
                ..Default::default()
            };
            tx.commit()?;
            return Ok(detail);
        }
        let asset =
            inventory::asset_projection(target, &row, &tx.children(&asset_key(target))?, |name| {
                context.field(target, kind, name, false)
            })?;
        let mut fields: Vec<_> = asset.intended.into_iter().filter_map(|f| f.field).collect();
        let mut relations = Vec::new();
        let mut related_keys = BTreeSet::new();
        let RelationPage {
            relations: candidates,
            related: adjacent,
            next: relations_next,
        } = if context.field(target, asset.kind, "relations", false) {
            tx.relation_page(context, target, working, read.relations_cursor.as_deref())?
        } else {
            RelationPage::default()
        };
        for relation in candidates {
            let from = parse_target(relation.from.as_ref())?;
            let to = parse_target(relation.to.as_ref())?;
            let other = if from == target { to } else { from };
            let row = adjacent.get(&other).ok_or(Error::Corrupt)?;
            let other_kind = wire::AssetKind::try_from(number(row, "kind")? as i32)
                .map_err(|_| Error::Corrupt)?;
            if number(row, "adoption")? != wire::Adoption::Adopted as u64
                || !context.readable(other, other_kind as i32)
                || !context.field(other, other_kind as i32, "relations", false)
            {
                continue;
            }
            let local = working::refines(
                target,
                wire::AssetKind::try_from(asset.kind).map_err(|_| Error::Corrupt)?,
                other_kind,
                relation.kind,
                from,
                to,
            );
            if !local {
                if working.focus.is_some() {
                    continue;
                }
                match selection.contains(other, &tx) {
                    Ok(()) => {}
                    Err(Error::Denied) => continue,
                    Err(error) => return Err(error),
                }
            }
            related_keys.insert(other);
            relations.push(relation);
        }
        let mut related = Vec::with_capacity(related_keys.len());
        for (target, row) in adjacent {
            if !related_keys.contains(&target) {
                continue;
            }
            let kind = number(&row, "kind")? as i32;
            let fields = if context.field(target, kind, "name", false) {
                row.get("name")
                    .and_then(Value::as_str)
                    .map(|s| wire::Field {
                        name: "name".into(),
                        value: Some(field::Value::Text(s.into())),
                    })
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };
            related.push(api::Item {
                target: Some(target_wire(target)),
                kind,
                revision: number(&row, "revision")?,
                fields,
            });
        }
        let (participants, participants_complete, group) =
            tx.workspace_network_fields(context, target, asset.kind, &mut fields)?;
        let current_addresses = if read.relations_cursor.is_none() {
            tx.current_addresses(context, target, asset.kind)?
        } else {
            Vec::new()
        };
        let mut detail = api::Detail {
            item: Some(api::Item {
                target: Some(target_wire(target)),
                kind: asset.kind,
                revision: asset.revision,
                fields,
            }),
            relations,
            observed: asset.observed,
            imported: asset.imported,
            participants,
            participants_complete,
            group,
            related,
            host_network: Vec::new(),
            current_addresses,
            relations_next,
            network_next: None,
            power_inputs: None,
            revision: basis,
            identity: if read.relations_cursor.is_none() {
                tx.host_identity(context, target, asset.kind)?
            } else {
                Vec::new()
            },
            path: None,
            childless: false,
        };
        if read.relations_cursor.is_none() {
            let itself = api::Query {
                focus: read.target.clone(),
                ..Default::default()
            };
            detail.path = tx.requested_paths(context, &itself, MAX_REPLY_BYTES)?.1;
            detail.childless = !tx
                .childless(context, std::slice::from_ref(&row), &BTreeSet::new())?
                .is_empty();
            tx.read_network_page(context, target, asset.kind, working, None, &mut detail)?;
        }
        tx.commit()?;
        Ok(detail)
    }

    pub(super) fn workspace_write(
        &self,
        context: &Context,
        write: api::Write,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let mut tx = self.begin()?;
        let input = (write.target.is_none()
            && working.expected.is_some()
            && matches!(
                wire::AssetKind::try_from(write.kind),
                Ok(wire::AssetKind::Prefix | wire::AssetKind::AddressReference)
            ))
        .then(|| write.encode_to_vec());
        if let Some(input) = &input
            && let Some(saved) = tx.creation_outcome(
                context,
                working,
                input,
                addresses::knowledge::Outcome::Revision("knowledge-write"),
            )?
        {
            return Ok(reply(api::reply::Result::Mutation(saved)));
        }
        let written = tx.context_write_with_prefix(
            context,
            write,
            working,
            now,
            addresses::knowledge::PrefixCreation::New,
        )?;
        let mut targets = Vec::with_capacity(if written.prefix.is_some() { 2 } else { 1 });
        targets.push(target_wire(written.target));
        if let Some(prefix) = written.prefix {
            targets.push(target_wire(prefix));
        }
        if let Some(input) = input {
            tx.save_creation_outcome(
                context,
                working,
                &input,
                &targets,
                now,
                addresses::knowledge::Outcome::Revision("knowledge-write"),
            )?;
        }
        Ok(mutation(tx.commit()?, targets))
    }
    pub(super) fn workspace_create(
        &self,
        context: &Context,
        create: api::Create,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        use wire::AssetKind as K;
        if create.addresses.len() > 16
            || (!create.addresses.is_empty()
                && !matches!(
                    K::try_from(create.kind),
                    Ok(K::Device | K::VirtualMachine | K::SoftwareInstallation)
                ))
        {
            return Err(Error::Invalid);
        }
        let mut seen = BTreeSet::new();
        for (index, address) in create.addresses.iter().enumerate() {
            let refused = |field: &str, reason| {
                Err(Error::field(format!("addresses[{index}].{field}"), reason))
            };
            let Ok(ip) = address.address.parse::<std::net::IpAddr>() else {
                return refused("address", FieldReason::InvalidAddress);
            };
            if address.vlan_tag.is_some_and(|n| !(1..=4094).contains(&n)) {
                return refused("vlan_tag", network::VLAN_RANGE);
            }
            if let Some(name) = &address.interface_name {
                responsibility::bounded_value("interface_name", name, 160)
                    .map_err(|error| error.within(format_args!("addresses[{index}]")))?;
            }
            if !seen.insert((ip, address.vlan_tag, address.interface_name.as_deref())) {
                return refused("address", FieldReason::Duplicate);
            }
        }
        drop(seen);
        let mut tx = self.begin()?;
        let target = tx.context_write(
            context,
            api::Write {
                kind: create.kind,
                changes: create.changes,
                parent: create.parent,
                ..Default::default()
            },
            working,
            now,
        )?;
        let local = api::WorkingContext {
            roots: working.roots.clone(),
            focus: Some(target_wire(target)),
            expected: Some(number(&tx.root, "revision")?),
        };
        let mut interfaces = BTreeMap::new();
        for (index, address) in create.addresses.into_iter().enumerate() {
            let parent = if let Some(name) = &address.interface_name {
                if let Some(interface) = interfaces.get(name) {
                    *interface
                } else {
                    let interface = tx
                        .context_write(
                            context,
                            api::Write {
                                kind: K::Interface as i32,
                                parent: Some(target_wire(target)),
                                changes: vec![wire::Field {
                                    name: "name".into(),
                                    value: Some(field::Value::Text(name.clone())),
                                }],
                                ..Default::default()
                            },
                            &local,
                            now,
                        )
                        // The interface is derived here; no `changes` entry names it.
                        .map_err(|error| {
                            error.relocate(|_| Some(format!("addresses[{index}].interface_name")))
                        })?;
                    interfaces.insert(name.clone(), interface);
                    interface
                }
            } else {
                target
            };
            let changes = address
                .vlan_tag
                .map(|n| wire::Field {
                    name: "vlan_tag".into(),
                    value: Some(field::Value::Integer(n.into())),
                })
                .into_iter()
                .collect();
            tx.workspace_address(
                context,
                api::Address {
                    address: Some(address.address),
                    prefix_length: address.prefix_length,
                    parent: Some(target_wire(parent)),
                    changes,
                    ..Default::default()
                },
                &api::WorkingContext {
                    focus: Some(target_wire(parent)),
                    ..local.clone()
                },
                now,
            )
            .map_err(|error| error.within(format_args!("addresses[{index}]")))?;
        }
        Ok(mutation(tx.commit()?, vec![target_wire(target)]))
    }
    pub(super) fn workspace_bulk(
        &self,
        context: &Context,
        bulk: api::Bulk,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        if bulk.targets.is_empty()
            || bulk.targets.len() > MAX_BULK
            || (bulk.remove && !bulk.changes.is_empty())
        {
            return Err(Error::Invalid);
        }
        let shared_field = if bulk.shared_fact {
            let [field] = bulk.changes.as_slice() else {
                return Err(Error::Invalid);
            };
            if bulk.remove
                || bulk.targets.len() >= crate::requirements::MAX_NODES
                || (field.name != "description"
                    && !omloom_contracts::equipment::FIELDS.contains(&field.name.as_str()))
            {
                return Err(Error::Invalid);
            }
            Some(field)
        } else {
            None
        };
        let mut tx = self.begin()?;
        let selection = tx.selection(context, working, true)?;
        if number(&tx.root, "revision")? != bulk.expected {
            return Err(Error::Conflict);
        }
        if let Some(field) = shared_field {
            tx.validate_field(wire::AssetKind::Device as i32, field)?;
        }
        let mut seen = BTreeSet::new();
        let mut write = api::Write {
            changes: bulk.changes,
            ..Default::default()
        };
        for target in &bulk.targets {
            let target = parse_target(Some(target))?;
            selection.contains(target, &tx)?;
            if !seen.insert(target) {
                return Err(Error::Invalid);
            }
            let row = tx.visible_asset(context, target)?;
            if bulk.remove {
                tx.workspace_remove(context, target, &row, now)?;
            } else {
                let kind = number(&row, "kind")? as i32;
                write.target = Some(target_wire(target));
                write.expected = Some(number(&row, "revision")?);
                write.kind = kind;
                if bulk.shared_fact {
                    if kind != wire::AssetKind::Device as i32 {
                        return Err(Error::Invalid);
                    }
                    if !context.field(target, kind, &write.changes[0].name, false) {
                        return Err(Error::Denied);
                    }
                    // Selection was admitted above. Device facts use the ordinary write
                    // owner without re-resolving the same working roots for each row.
                    tx.workspace_write_inner(context, &write, now, false)?;
                } else {
                    tx.context_write(context, write.clone(), working, now)?;
                }
            }
        }
        Ok(mutation(tx.commit()?, bulk.targets))
    }
}

impl Tx<'_> {
    pub(super) fn context_write(
        &mut self,
        context: &Context,
        write: api::Write,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<AssetRef> {
        self.context_write_with_prefix(
            context,
            write,
            working,
            now,
            addresses::knowledge::PrefixCreation::New,
        )
        .map(|written| written.target)
    }
    pub(super) fn context_import_write(
        &mut self,
        context: &Context,
        write: api::Write,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<AssetRef> {
        if write.kind == wire::AssetKind::L2Domain as i32
            && write
                .changes
                .iter()
                .any(|field| field.name == "participants")
        {
            return self.import_segment(context, write, working, now);
        }
        self.context_write_with_prefix(
            context,
            write,
            working,
            now,
            addresses::knowledge::PrefixCreation::RefreshRelated,
        )
        .map(|written| written.target)
    }
    fn context_write_with_prefix(
        &mut self,
        context: &Context,
        write: api::Write,
        working: &api::WorkingContext,
        now: u64,
        prefix_creation: addresses::knowledge::PrefixCreation,
    ) -> Result<ContextWrite> {
        if write.target.is_none() && write.kind == wire::AssetKind::PhysicalPosition as i32 {
            return Err(Error::Invalid);
        }
        if write.kind == wire::AssetKind::AddressReference as i32 {
            if write.changes.is_empty() || write.changes.len() > MAX_FIELDS {
                return Err(Error::Invalid);
            }
            let mut seen = BTreeSet::new();
            for field in &write.changes {
                if !seen.insert(&field.name) {
                    return Err(Error::Invalid);
                }
                self.validate_field(write.kind, field)?;
            }
            let mut request = super::addresses::from_write(write)?;
            let prefix =
                self.prepare_address_prefix(context, &mut request, working, now, prefix_creation)?;
            let clear = request.clear_prefix;
            let target = self.workspace_address(context, request, working, now)?;
            self.set_address_prefix(context, target, prefix, clear, working, now)?;
            return Ok(ContextWrite { target, prefix });
        }
        if write.kind == wire::AssetKind::Prefix as i32
            && (write.target.is_none()
                || write
                    .changes
                    .iter()
                    .any(|field| network_column(&field.name)))
        {
            let (network, changes) = self.prefix_write(context, write)?;
            let store = self.store;
            let targets =
                store.workspace_network_in(self, context, network, working, now, changes)?;
            return Ok(ContextWrite {
                target: parse_target(targets.first())?,
                prefix: None,
            });
        }
        let parent = if write.target.is_none() {
            self.creation_parent(
                context,
                working,
                write.parent.as_ref(),
                wire::AssetKind::try_from(write.kind).map_err(|_| Error::Invalid)?,
            )?
        } else {
            if write.parent.is_some() {
                return Err(Error::Invalid);
            }
            self.selection(context, working, true)?
                .contains(parse_target(write.target.as_ref())?, self)?;
            None
        };
        let kind = wire::AssetKind::try_from(write.kind).map_err(|_| Error::Invalid)?;
        let target = self.workspace_write(context, write, now)?;
        self.attach_created(context, target, kind, parent, now)?;
        Ok(ContextWrite {
            target,
            prefix: None,
        })
    }
}

impl Store {
    pub(super) fn workspace_relation(
        &self,
        context: &Context,
        request: api::Relationship,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let mut relation = request.relation.ok_or(Error::Invalid)?;
        if relation.kind == wire::RelationKind::AssignedTo as i32 {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin()?;
        let selection = tx.selection(context, working, true)?;
        let authority = tx.workspace_authority()?;
        if relation.revision == 0 {
            if !relation.relation_id.is_empty()
                || !relation.authority_id.is_empty()
                || request.remove
            {
                return Err(Error::Invalid);
            }
            relation.relation_id = RelationId::generate().to_string();
        } else {
            let id: RelationId = relation.relation_id.parse().map_err(|_| Error::Invalid)?;
            let row = tx.get(&format!("relation/{id}"))?.ok_or(Error::Missing)?;
            let existing = super::super::inventory::relation_projection(&row)?;
            if existing.revision != relation.revision || existing.authority_id != authority {
                return Err(Error::Conflict);
            }
            tx.check_relationship(context, &selection, &existing)?;
            if request.remove {
                if existing.kind == wire::RelationKind::RunsOn as i32 {
                    let guest = parse_target(existing.from.as_ref())?;
                    if number(&tx.asset(guest)?, "kind")? == wire::AssetKind::VirtualMachine as u64
                    {
                        tx.require_no_pending_operations(guest)?;
                    }
                }
                if existing.kind == wire::RelationKind::ReleaseOf as i32
                    && tx.release_is_installed(parse_target(existing.from.as_ref())?)?
                {
                    return Err(Error::Conflict);
                }
                tx.require_structural_relation_edit(&existing)?;
                tx.remove_binding_relation(&existing, &context.actor, now)?;
                return Ok(mutation(tx.commit()?, Vec::new()));
            }
        }
        relation.authority_id = authority;
        let (from, to) = tx.check_relationship(context, &selection, &relation)?;
        if relation.kind == wire::RelationKind::MemberOf as i32
            && number(&tx.asset(from)?, "kind")? == wire::AssetKind::AddressReference as u64
            && number(&tx.asset(to)?, "kind")? == wire::AssetKind::Prefix as u64
        {
            let fact = tx
                .get(&format!("network/{}", network::identity(from)))?
                .ok_or(Error::Missing)?;
            let prefix = tx
                .get(&format!("network/{}", network::identity(to)))?
                .ok_or(Error::Missing)?;
            tx.check_prefix_fact(context, from, &fact, &prefix)?;
        }
        if relation.kind == wire::RelationKind::RunsOn as i32
            && number(&tx.asset(from)?, "kind")? == wire::AssetKind::VirtualMachine as u64
            && number(&tx.asset(to)?, "kind")? == wire::AssetKind::SoftwareInstallation as u64
            && !context.field(
                to,
                wire::AssetKind::SoftwareInstallation as i32,
                "virtualization_role",
                false,
            )
        {
            return Err(Error::Denied);
        }
        if relation.revision == 0 {
            let rows=tx.query("MATCH (a:OmRow {key:$from})-[:OmRelationFrom]->(r:OmRow)-[:OmRelationTo]->(b:OmRow {key:$to}) WHERE r.kind=$kind RETURN properties(r) AS p LIMIT 1",params([("from",text(asset_key(from))),("to",text(asset_key(to))),("kind",Value::Int(relation.kind as i64))]))?;
            for row in rows {
                let existing = super::super::inventory::relation_projection(&row)?;
                if existing.from == relation.from
                    && existing.to == relation.to
                    && existing.kind == relation.kind
                    && existing.authority_id == relation.authority_id
                {
                    return Ok(mutation(
                        tx.commit()?,
                        vec![target_wire(from), target_wire(to)],
                    ));
                }
            }
        }
        let expected = if relation.revision == 0 {
            None
        } else {
            Some(relation.revision)
        };
        relation.revision = expected.unwrap_or(0).checked_add(1).ok_or(Error::Limit)?;
        tx.save_typed_relation(&relation, expected, &context.actor, now)?;
        Ok(mutation(
            tx.commit()?,
            vec![target_wire(from), target_wire(to)],
        ))
    }
}

impl Tx<'_> {
    pub(super) fn workspace_write(
        &mut self,
        context: &Context,
        write: api::Write,
        now: u64,
    ) -> Result<AssetRef> {
        self.workspace_write_inner(context, &write, now, false)
    }
    pub(super) fn workspace_network_write(
        &mut self,
        context: &Context,
        write: api::Write,
        now: u64,
    ) -> Result<AssetRef> {
        self.workspace_write_inner(context, &write, now, true)
    }
    fn workspace_write_inner(
        &mut self,
        context: &Context,
        write: &api::Write,
        now: u64,
        network: bool,
    ) -> Result<AssetRef> {
        let target = write
            .target
            .as_ref()
            .map(|t| parse_target(Some(t)))
            .transpose()?
            .unwrap_or_else(new_target);
        let kind = wire::AssetKind::try_from(write.kind).map_err(|_| Error::Invalid)?;
        if kind == wire::AssetKind::Unspecified {
            return Err(Error::Invalid);
        }
        if write.target.is_none()
            && !network
            && matches!(
                kind,
                wire::AssetKind::IpAddress
                    | wire::AssetKind::Prefix
                    | wire::AssetKind::Vlan
                    | wire::AssetKind::AddressGroup
            )
        {
            return Err(Error::Invalid);
        }
        let key = asset_key(target);
        let old = self.get(&key)?;
        if write.target.is_some() && old.is_none() {
            return Err(Error::Missing);
        }
        if self.get(&format!("removed/{}", target.asset))?.is_some() {
            return Err(Error::Conflict);
        }
        if old.as_ref().map(|p| number(p, "revision")).transpose()? != write.expected {
            return Err(Error::Conflict);
        }
        if let Some(row) = &old {
            if number(row, "adoption")? != wire::Adoption::Adopted as u64 {
                return Err(Error::Conflict);
            }
            if super::super::target(row)? != target || number(row, "kind")? as i32 != write.kind {
                return Err(Error::Conflict);
            }
            // Network forms echo a readable name; unchanged text needs no rename grant.
            if network
                && context.field(target, write.kind, "name", false)
                && let [
                    wire::Field {
                        name,
                        value: Some(wire::field::Value::Text(value)),
                    },
                ] = write.changes.as_slice()
                && name == "name"
                && row.get("name").and_then(Value::as_str) == Some(value.as_str())
            {
                return Ok(target);
            }
        }
        if network && kind == wire::AssetKind::L2Domain && write.changes.is_empty() {
            if !context.field(target, write.kind, "network", true) {
                return Err(Error::Denied);
            }
        } else if !(network && kind == wire::AssetKind::Prefix && write.changes.is_empty()) {
            self.require_changes(context, target, write.kind, &write.changes)?;
        }
        self.validate_software_state(target, kind, &write.changes)?;
        if old.is_none()
            && kind == wire::AssetKind::Device
            && write
                .changes
                .iter()
                .any(|f| f.name == "virtualization_role")
        {
            return Err(Error::Invalid);
        }
        let authority = self.workspace_authority()?;
        let mut changed = old.is_none();
        for field in &write.changes {
            let field_key = format!("{key}/intent/{}", field.name);
            let prior = self.get(&field_key)?;
            if kind == wire::AssetKind::Device
                && field.name == "virtualization_role"
                && prior.is_none()
            {
                return Err(Error::Invalid);
            }
            if prior
                .as_ref()
                .is_some_and(|p| super::super::inventory::field_matches(field, p))
            {
                continue;
            }
            let mut data = super::super::inventory::subject_field_props(write.kind, field)?;
            data.extend(props([
                ("layer", text("intent")),
                ("authority", text(&authority)),
            ]));
            changed |=
                self.put_against(&field_key, &key, Class::Inventory, data, prior.as_ref())?;
        }
        if !changed {
            return Ok(target);
        }
        let revision = write
            .expected
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(Error::Limit)?;
        let mut row = target_props(target);
        row.extend(props([
            ("kind", Value::Int(write.kind.into())),
            (
                "adoption",
                Value::Int(wire::Adoption::Adopted as i32 as i64),
            ),
            ("revision", int(revision)?),
        ]));
        for field in ["name", "virtualization_role"] {
            if let Some(value) = self.get(&format!("{key}/intent/{field}"))? {
                hot_field(&inventory::read_field(&value)?, &mut row);
            }
        }
        self.put_against(&key, "assets", Class::Inventory, row, old.as_ref())?;
        if kind == wire::AssetKind::Container
            && write.changes.iter().any(|field| {
                matches!(
                    field.name.as_str(),
                    "runtime_object_id" | "runtime_lifetime"
                )
            })
        {
            self.bind_container_runtime(target, None)?;
        }
        self.audit(&key, &context.actor, "inventory.accepted", revision, now)?;
        Ok(target)
    }
    pub(super) fn workspace_authority(&mut self) -> Result<String> {
        match self.get("workspace/authority")? {
            Some(p) => string(&p, "authority"),
            None => {
                let id = AuthorityId::generate().to_string();
                self.put(
                    "workspace/authority",
                    "workspace",
                    Class::Inventory,
                    props([("authority", text(&id))]),
                )?;
                Ok(id)
            }
        }
    }
    pub(super) fn workspace_remove(
        &mut self,
        context: &Context,
        target: AssetRef,
        row: &Properties,
        now: u64,
    ) -> Result<()> {
        if !context.field(target, number(row, "kind")? as i32, "remove", true) {
            return Err(Error::Denied);
        }
        let key = asset_key(target);
        // Existing operation/retirement code owns uncertain effects and identity fences.
        self.require_no_account_references(target)?;
        self.require_no_pending_operations(target)?;
        self.require_no_physical_reservations(target)?;
        if number(row, "kind")? == wire::AssetKind::AddressReference as u64 {
            self.set_address_prefix(
                context,
                target,
                None,
                true,
                &api::WorkingContext {
                    expected: Some(number(&self.root, "revision")?),
                    ..Default::default()
                },
                now,
            )?;
        }
        let linked = self.query("MATCH (n:OmRow) WHERE n.parent='relations' AND (n.asset=$asset OR n.to_asset=$asset) RETURN properties(n) AS p LIMIT 1",params([("asset", text(target.asset.to_string()))]))?;
        if !linked.is_empty() {
            return Err(Error::Conflict);
        }
        let scope = format!("{}/{}", target.asset, target.incarnation);
        self.require_no_ipam_references(target)?;
        let network_key = format!("network/{scope}");
        if let Some(network) = self.get(&network_key)? {
            let members = self.children(&format!("members/{scope}"))?;
            if !members.is_empty() {
                return Err(Error::Conflict);
            }
            if let Some(namespace) = network.get("namespace") {
                self.delete(namespace.as_str().ok_or(Error::Corrupt)?)?;
            }
            if let Some(group) = network::groups::group_of(&network)? {
                let root = self.asset(group)?;
                self.workspace_group_member_owner(
                    context,
                    group,
                    Some(number(&root, "revision")?),
                )?;
                self.workspace_advance(group, &context.actor, "group.addresses", now)?;
            }
            self.delete(&network_key)?;
        }
        let group_key = format!("group/{scope}");
        if let Some(group) = self.get(&group_key)? {
            if !self.children(&format!("members/{scope}"))?.is_empty() {
                return Err(Error::Conflict);
            }
            if let Some(namespace) = group.get("namespace").and_then(Value::as_str) {
                self.delete(namespace)?;
            }
            self.delete(&group_key)?;
        }
        self.retire_current_facts(target)?;
        self.remove_physical_offers(target)?;
        self.delete(&format!("physical/{scope}"))?;
        if number(row, "kind")? == wire::AssetKind::Cable as u64 {
            self.remove_cable_ends(target)?;
        }
        let mappings = self.query("MATCH (n:OmRow {asset:$asset}) WHERE n.parent='csv-mappings' AND n.incarnation=$incarnation AND n.class=$class RETURN properties(n) AS p LIMIT 2049", params([("asset", text(target.asset.to_string())), ("incarnation", text(target.incarnation.to_string())), ("class", Value::Int(Class::Inventory as i64))]))?;
        if mappings.len() > MAX_CHILDREN {
            return Err(Error::Limit);
        }
        for mapping in mappings {
            self.delete(&string(&mapping, "key")?)?;
        }
        for child in self.children(&key)? {
            let child_key = string(&child, "key")?;
            if child.get("layer") == Some(&text("mapping")) {
                let mut checkpoint = child.clone();
                super::super::operations::strip_envelope(&mut checkpoint);
                self.put_against(
                    &child_key,
                    &key,
                    Class::Checkpoint,
                    checkpoint,
                    Some(&child),
                )?;
            } else {
                self.delete(&child_key)?;
            }
        }
        self.delete(&key)?;
        self.put(
            &format!("removed/{}", target.asset),
            "removed",
            Class::Checkpoint,
            target_props(target),
        )?;
        self.audit(
            &key,
            &context.actor,
            "inventory.removed",
            number(row, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?,
            now,
        )?;
        Ok(())
    }
}

pub(super) fn query_fingerprint(query: &api::Query, context: &Context) -> String {
    let mut canonical = query.clone();
    canonical.cursor = None;
    let mut digest = Sha256::new();
    digest.update(canonical.encode_to_vec());
    digest.update(context.actor.as_bytes());
    digest.update(format!("{:?}", context.grants).as_bytes());
    base16ct::lower::encode_string(&digest.finalize())
}
pub(super) fn network_column(name: &str) -> bool {
    [
        "cidr",
        "address_space",
        "link_scope",
        "routing_context",
        "sharing",
        "vrid",
        "vlan_id",
        "address",
        "prefix_length",
        "meaning",
        "zone",
        "binding",
        "broadcast",
    ]
    .contains(&name)
}
pub(super) fn validate_column(name: &str, definitions: &[api::Definition]) -> Result<()> {
    if [
        "cpu_model",
        "logical_cpus",
        "visible_memory_bytes",
        "name",
        "description",
        "serial",
        "dns_name",
        "virtualization_role",
        "vlan_tag",
        "cidr",
        "address_space",
        "link_scope",
        "routing_context",
        "sharing",
        "vrid",
        "vlan_id",
        "address",
        "prefix_length",
        "meaning",
        "zone",
        "binding",
        "broadcast",
    ]
    .contains(&name)
        || software::known_field(name)
        || omloom_contracts::equipment::FIELDS.contains(&name)
        || definitions.iter().any(|d| d.id == name && !d.retired)
    {
        Ok(())
    } else {
        Err(Error::Incomplete)
    }
}
pub(super) fn validate_predicate(
    predicate: &api::Predicate,
    definitions: &[api::Definition],
) -> Result<()> {
    // Mapping identities are explicitly reviewed in the reconciliation flow,
    // not searchable text that could reveal an undisclosable canonical target.
    if predicate.field == "binding" {
        return Err(Error::Invalid);
    }
    validate_column(&predicate.field, definitions)?;
    if let Some(definition) = definitions.iter().find(|d| d.id == predicate.field) {
        if predicate.definition_generation != Some(definition.generation) {
            return Err(Error::Incomplete);
        }
        super::definitions::validate_value(
            definition,
            predicate.value.as_ref().ok_or(Error::Invalid)?,
        )?;
    } else {
        if predicate.definition_generation.is_some() {
            return Err(Error::Invalid);
        }
        match predicate.value.as_ref().and_then(|v| v.value.as_ref()) {
            Some(field::Value::Integer(_))
                if predicate.field == "vrid"
                    || predicate.field == "vlan_id"
                    || predicate.field == "vlan_tag"
                    || predicate.field == "prefix_length"
                    || predicate.field == "logical_cpus"
                    || predicate.field == "visible_memory_bytes" => {}
            Some(field::Value::Text(s))
                if s.len() <= 2048
                    && predicate.field != "vrid"
                    && predicate.field != "vlan_id"
                    && predicate.field != "vlan_tag"
                    && predicate.field != "prefix_length"
                    && predicate.field != "logical_cpus"
                    && predicate.field != "visible_memory_bytes" => {}
            Some(field::Value::Clear(EXPLICIT_CLEAR)) if !network_column(&predicate.field) => {}
            _ => return Err(Error::Invalid),
        }
    }
    if predicate
        .value
        .as_ref()
        .is_none_or(|v| v.name != predicate.field)
    {
        return Err(Error::Invalid);
    }
    Ok(())
}
