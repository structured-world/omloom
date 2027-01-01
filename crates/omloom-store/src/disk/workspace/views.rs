use super::*;
use crate::disk::table::{Column, Table, Type, table};

const MAX_VIEWS: usize = 256;

pub(in crate::disk) static VIEW: Table = table!(
    "OmSavedView",
    "view_id",
    |_| Ok(Class::Inventory),
    &[
        Column::new("name", Type::Text).required(),
        Column::new("owner", Type::Text).required(),
        Column::new("revision", Type::Int).required(),
        // Teams that see the view, and those of them that may change it.
        Column::new("audiences", Type::Texts).required(),
        Column::new("editors", Type::Texts).required(),
        Column::new("query", Type::Bytes).required(),
    ],
);

fn visible(view: &api::SavedView, context: &Context) -> bool {
    view.owner == context.actor || view.audiences.iter().any(|a| context.teams.contains(a))
}
fn editable(view: &api::SavedView, context: &Context) -> bool {
    view.owner == context.actor || view.editors.iter().any(|a| context.teams.contains(a))
}
fn decode(row: &Properties) -> Result<api::SavedView> {
    Ok(api::SavedView {
        id: string(row, "view_id")?,
        name: string(row, "name")?,
        owner: string(row, "owner")?,
        revision: number(row, "revision")?,
        query: Some(Box::new(
            api::Query::decode(binary(row, "query")?).map_err(|_| Error::Corrupt)?,
        )),
        audiences: read_strings(row, "audiences")?,
        editors: read_strings(row, "editors")?,
    })
}
fn visible_layouts<'a>(
    tx: &Tx<'_>,
    context: &Context,
    queries: impl IntoIterator<Item = &'a mut api::Query>,
) -> Result<BTreeSet<AssetRef>> {
    let mut keys = BTreeSet::new();
    let mut layouts = Vec::new();
    for query in queries {
        let Some(layout) = query
            .network
            .as_mut()
            .and_then(|network| network.layout.as_mut())
        else {
            continue;
        };
        if query.view != api::View::Network as i32 || layout.pins.len() > 64 {
            return Err(Error::Limit);
        }
        let mut targets = Vec::with_capacity(layout.pins.len());
        for pin in &layout.pins {
            let target = parse_target(pin.target.as_ref())?;
            if targets.contains(&target)
                || !(-4096..=4096).contains(&pin.x)
                || !(-4096..=4096).contains(&pin.y)
            {
                return Err(Error::Invalid);
            }
            keys.insert(asset_key(target));
            targets.push(target);
        }
        layouts.push((layout, targets));
    }
    let mut permitted = BTreeSet::new();
    let mut current = BTreeSet::new();
    let mut keys = keys.into_iter();
    loop {
        let batch: Vec<_> = keys.by_ref().take(128).map(text).collect();
        if batch.is_empty() {
            break;
        }
        let rows = tx.query(
            "UNWIND $keys AS key MATCH (a:OmAsset {asset_id:key}) WHERE a.adoption=$adopted RETURN {asset_id:a.asset_id,incarnation:a.incarnation,kind:a.kind} AS p LIMIT 128",
            params([
                ("keys", Value::Array(batch)),
                ("adopted", Value::Int(wire::Adoption::Adopted as i64)),
            ]),
        )?;
        for row in rows {
            let reference = stored::resource(&row)?;
            current.insert(reference);
            if context.readable(reference, number(&row, "kind")? as i32) {
                permitted.insert(reference);
            }
        }
    }
    for (layout, targets) in layouts {
        let mut targets = targets.into_iter();
        layout.pins.retain(|_| {
            targets
                .next()
                .is_some_and(|target| permitted.contains(&target))
        });
    }
    Ok(current)
}

fn pins(query: &api::Query) -> &[api::NetworkPin] {
    query
        .network
        .as_ref()
        .and_then(|network| network.layout.as_ref())
        .map_or(&[], |layout| layout.pins.as_slice())
}

impl Store {
    pub(super) fn workspace_views(&self, context: &Context) -> Result<Vec<api::SavedView>> {
        let tx = self.begin()?;
        let mut views = Vec::new();
        for row in tx.all(&VIEW, MAX_VIEWS)? {
            let view = decode(&row)?;
            if visible(&view, context) {
                views.push(view);
            }
        }
        visible_layouts(
            &tx,
            context,
            views
                .iter_mut()
                .filter_map(|view| view.query.as_deref_mut()),
        )?;
        tx.commit()?;
        Ok(views)
    }
    pub(super) fn workspace_save_view(
        &self,
        context: &Context,
        request: api::SaveView,
        now: u64,
    ) -> Result<api::Reply> {
        let mut view = request.view.ok_or(Error::Invalid)?;
        if request.remove {
            let id = view
                .id
                .parse::<AuthorityId>()
                .map_err(|_| Error::Invalid)?
                .to_string();
            let mut tx = self.begin()?;
            let row = tx.find(&VIEW, &id)?.ok_or(Error::Missing)?;
            if string(&row, "owner")? != context.actor {
                return Err(Error::Denied);
            }
            if number(&row, "revision")? != view.revision {
                return Err(Error::Conflict);
            }
            tx.remove_against(&VIEW, &id, &row)?;
            tx.audit(
                &format!("view/{id}"),
                &context.actor,
                "view.removed",
                view.revision,
                now,
            )?;
            return Ok(mutation(tx.commit()?, Vec::new()));
        }
        if view.name.trim().is_empty() {
            return Err(Error::field("name", FieldReason::Required));
        }
        if view.name.len() > 100 {
            return Err(Error::field("name", FieldReason::TooLong { bytes: 100 }));
        }
        if view.audiences.len() > 16 || view.editors.len() > 16 {
            return Err(Error::Invalid);
        }
        let query = view.query.as_mut().ok_or(Error::Invalid)?;
        query.cursor = None;
        if let Some(network) = &mut query.network {
            network.include_topology = false;
            if network.sites.is_empty() && !network.unplaced && network.layout.is_none() {
                query.network = None;
            }
        }
        if query.encoded_len() > 8192
            || query.predicates.len() > 8
            || query.columns.len() > MAX_FIELDS
        {
            return Err(Error::Limit);
        }
        // Definition metadata and its query validity are independent of whether
        // the current author happens to have matching assets.
        let definitions = self.workspace_definitions(context)?;
        for predicate in &query.predicates {
            super::assets::validate_predicate(predicate, &definitions)?;
        }
        for column in &query.columns {
            super::assets::validate_column(column, &definitions)?;
        }
        if let Some(filter) = &query.responsibility {
            super::responsibility::validate_filter(filter)?;
        }
        let mut tx = self.begin()?;
        if let Some(network) = &query.network
            && !network.sites.is_empty()
        {
            if network.unplaced {
                return Err(Error::Invalid);
            }
            tx.validate_sites(context, &network.sites)?;
        }
        let old = if view.id.is_empty() {
            if view.revision != 0 || (!view.owner.is_empty() && view.owner != context.actor) {
                return Err(Error::Denied);
            }
            view.id = AuthorityId::generate().to_string();
            view.owner.clone_from(&context.actor);
            None
        } else {
            view.id.parse::<AuthorityId>().map_err(|_| Error::Invalid)?;
            Some(tx.find(&VIEW, &view.id)?.ok_or(Error::Missing)?)
        };
        let previous = old.as_ref().map(decode).transpose()?;
        if let Some(previous) = &previous {
            if !visible(previous, context) || !editable(previous, context) {
                return Err(Error::Denied);
            }
            if previous.revision != view.revision {
                return Err(Error::Conflict);
            }
            let audience_changed = previous.audiences != view.audiences
                || previous.editors != view.editors
                || previous.owner != view.owner;
            if audience_changed && previous.owner != context.actor {
                return Err(Error::Denied);
            }
            if previous.owner != view.owner && !context.recipients.contains(&view.owner) {
                return Err(Error::Denied);
            }
        }
        let previous_query = previous.as_ref().and_then(|saved| saved.query.as_deref());
        let mut readable_previous = previous_query.filter(|q| !pins(q).is_empty()).cloned();
        let current = visible_layouts(
            &tx,
            context,
            core::iter::once(query.as_mut()).chain(readable_previous.iter_mut()),
        )?;
        let mut hidden = Vec::new();
        if let (Some(previous), Some(readable)) = (previous_query, readable_previous.as_ref()) {
            for pin in pins(previous) {
                if current.contains(&parse_target(pin.target.as_ref())?)
                    && !pins(readable).contains(pin)
                {
                    hidden.push(pin.clone());
                }
            }
        }
        let existing_audiences = old
            .as_ref()
            .map(|p| read_strings(p, "audiences"))
            .transpose()?
            .unwrap_or_default();
        if view
            .audiences
            .iter()
            .any(|a| !existing_audiences.contains(a) && !context.teams.contains(a))
            || view.editors.iter().any(|a| !view.audiences.contains(a))
        {
            return Err(Error::Denied);
        }
        let disclosure = !view.audiences.is_empty()
            || old
                .as_ref()
                .is_some_and(|p| string(p, "owner").ok().as_ref() != Some(&view.owner));
        if !hidden.is_empty()
            && (view
                .audiences
                .iter()
                .any(|a| !existing_audiences.contains(a))
                || previous
                    .as_ref()
                    .is_some_and(|saved| saved.owner != view.owner))
        {
            return Err(Error::Denied);
        }
        if disclosure && request.publish {
            let query = view.query.as_ref().ok_or(Error::Invalid)?;
            for reference in query
                .roots
                .iter()
                .chain(query.focus.iter())
                .chain(pins(query).iter().filter_map(|pin| pin.target.as_ref()))
            {
                let target = parse_target(Some(reference))?;
                let row = tx.visible_asset(context, target)?;
                if number(&row, "kind")? == wire::AssetKind::ProviderAccount as u64
                    && !context.field(
                        target,
                        wire::AssetKind::ProviderAccount as i32,
                        "account.share",
                        true,
                    )
                {
                    return Err(Error::Denied);
                }
            }
        }
        if disclosure && !request.publish {
            tx.commit()?;
            return Ok(reply(api::reply::Result::Views(api::Views {
                items: vec![view],
            })));
        }
        let mut stored = view.clone();
        if !hidden.is_empty() {
            let query = stored.query.as_mut().ok_or(Error::Invalid)?;
            if query.view != api::View::Network as i32 {
                return Err(Error::Denied);
            }
            let layout = query
                .network
                .get_or_insert_with(Default::default)
                .layout
                .get_or_insert_with(Default::default);
            if layout.pins.len() + hidden.len() > 64 {
                return Err(Error::Limit);
            }
            if let (Some(previous), Some(readable)) = (previous_query, readable_previous.as_ref())
                && layout.pins == pins(readable)
            {
                // Unchanged visible positions keep their original interleaving with hidden pins.
                layout.pins = pins(previous)
                    .iter()
                    .filter(|pin| hidden.contains(pin) || pins(readable).contains(pin))
                    .cloned()
                    .collect();
            } else {
                layout.pins.extend(hidden);
            }
            if query.encoded_len() > 8192 {
                return Err(Error::Limit);
            }
        }
        if previous.as_ref() == Some(&stored) {
            tx.commit()?;
            return Ok(reply(api::reply::Result::Views(api::Views {
                items: vec![view],
            })));
        }
        view.revision = view.revision.checked_add(1).ok_or(Error::Limit)?;
        stored.revision = view.revision;
        tx.require_view_capacity(&stored)?;
        tx.save_against(
            &VIEW,
            &view.id,
            props([
                ("name", text(&view.name)),
                ("owner", text(&view.owner)),
                ("revision", int(view.revision)?),
                ("audiences", strings(&view.audiences)),
                ("editors", strings(&view.editors)),
                (
                    "query",
                    Value::Binary(stored.query.as_ref().ok_or(Error::Invalid)?.encode_to_vec()),
                ),
            ]),
            old.as_ref(),
        )?;
        tx.audit(
            &format!("view/{}", view.id),
            &context.actor,
            "view.saved",
            view.revision,
            now,
        )?;
        tx.commit()?;
        Ok(reply(api::reply::Result::Views(api::Views {
            items: vec![view],
        })))
    }
}

impl Tx<'_> {
    fn require_view_capacity(&self, next: &api::SavedView) -> Result<()> {
        let size = next.encoded_len();
        let mut bytes = 1 + prost::length_delimiter_len(size) + size;
        let mut count = 1;
        // Bound the complete collection, including overlapping audiences, without
        // persisting per-reader copies or adding work to startup reads.
        for row in &self.all(&VIEW, MAX_VIEWS)? {
            if row.get("view_id").and_then(Value::as_str) == Some(next.id.as_str()) {
                continue;
            }
            count += 1;
            let size = decode(row)?.encoded_len();
            bytes += 1 + prost::length_delimiter_len(size) + size;
            if count > MAX_VIEWS || bytes > MAX_REPLY_BYTES {
                return Err(Error::Limit);
            }
        }
        // Views is field 6 of Reply, with a one-byte message tag.
        if 1 + prost::length_delimiter_len(bytes) + bytes > MAX_REPLY_BYTES {
            return Err(Error::Limit);
        }
        Ok(())
    }
}
