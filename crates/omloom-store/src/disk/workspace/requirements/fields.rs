use super::*;

/// One evaluation owns this bounded read snapshot; it is never persisted or shared across requests.
#[derive(Default)]
pub(super) struct Inputs {
    pub assets: BTreeMap<String, Properties>,
    /// Accepted values by resource and field name.
    pub accepted: BTreeMap<(String, String), wire::IntendedField>,
    pub observed: BTreeMap<(String, String), Vec<evidence::Claim>>,
}

impl Inputs {
    pub fn load(
        tx: &Tx<'_>,
        context: &Context,
        request: &api::EvaluateRequirements,
        selected: &[core::Decision],
    ) -> Result<Self> {
        let mut conditions = Vec::with_capacity(request.nodes.len());
        let mut keys = BTreeSet::new();
        for (node, decision) in request.nodes.iter().zip(selected) {
            if decision.reason == core::Reason::NotSelected {
                continue;
            }
            if let Some(api::requirement_node::Expression::Field(condition)) = &node.expression {
                validate_field_condition(condition)?;
                keys.insert(asset_key(parse_target(condition.target.as_ref())?));
                conditions.push(condition);
            }
        }
        let mut input = Self::default();
        if keys.is_empty() {
            return Ok(input);
        }
        for row in tx.query(
            "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN properties(n) AS p LIMIT 65",
            params([("keys", Value::Array(keys.iter().map(text).collect()))]),
        )? {
            input.assets.insert(string(&row, "asset_id")?, row);
        }
        let mut accepted = BTreeSet::new();
        let mut observed = BTreeSet::new();
        for condition in conditions {
            let target = parse_target(condition.target.as_ref())?;
            let parent = asset_key(target);
            let Some(row) = input.assets.get(&parent) else {
                continue;
            };
            let kind = number(row, "kind")? as i32;
            let field = &condition.expected.as_ref().ok_or(Error::Invalid)?.name;
            // A protected value is not taken, even if another requested field is allowed.
            if stored::resource(row)? != target
                || !context.readable(target, kind)
                || !context.field(target, kind, field, false)
                || number(row, "adoption")? != wire::Adoption::Adopted as u64
            {
                continue;
            }
            match api::RequirementLayer::try_from(condition.layer).map_err(|_| Error::Invalid)? {
                api::RequirementLayer::Accepted => {
                    accepted.insert((parent, field.clone()));
                }
                api::RequirementLayer::Observed => {
                    observed.insert((parent, field.clone()));
                }
                _ => return Err(Error::Invalid),
            }
        }
        input.accepted = tx.accepted_selected(&input.assets, accepted)?;
        for (asset, claim) in tx.observed_selected(&observed, 2048)? {
            let values = input
                .observed
                .entry((asset, claim.field.clone()))
                .or_default();
            if values.len() == 32 {
                return Err(Error::Limit);
            }
            values.push(claim);
        }
        Ok(input)
    }
}
