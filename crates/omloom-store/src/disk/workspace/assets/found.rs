//! Resources found by the text of their accepted values.
use super::*;

/// Built-in values a search looks into, each with its lower-case text on `a`.
const SEARCHED: [(&str, &str); 4] = [
    ("name", "a.name_sort"),
    ("description", "toLower(a.description)"),
    ("serial", "toLower(a.serial)"),
    ("dns_name", "toLower(a.dns_name)"),
];

/// What a search adds to the statement that selects resources as `a`.
pub(super) struct Search {
    /// Holds for the resources that match in a value the caller may read.
    pub(super) clause: String,
    /// Binds every resource that can match, when that is narrower than all of them.
    pub(super) entry: Option<String>,
}

fn any(terms: &[String]) -> String {
    if terms.is_empty() {
        "false".into()
    } else {
        format!("({})", terms.join(" OR "))
    }
}

impl Tx<'_> {
    /// Looks for `term` in lower case. `narrowed` says the statement already starts from
    /// few resources, so values of defined fields are probed for each of them; otherwise
    /// the resources holding a matching value are found first.
    pub(super) fn text_search(
        &self,
        context: &Context,
        term: &str,
        definitions: &[api::Definition],
        narrowed: bool,
        values: &mut HashMap<String, Value>,
    ) -> Result<Search> {
        let wanted = parameter(values, text(term));
        let mut terms = Vec::new();
        for (field, lowered) in SEARCHED {
            let allowed = visible_clause(context, Some(field), values);
            if allowed != "false" {
                // Only an accepted value is searched, not a label derived from other facts.
                terms.push(format!(
                    "({allowed} AND (CASE WHEN a.{field}_authority IS NOT NULL AND a.{field} IS NOT NULL THEN {lowered} CONTAINS {wanted} ELSE false END))"
                ));
            }
        }
        // Definitions the caller reads under the same condition share one probe.
        let mut defined = BTreeMap::<String, Vec<&str>>::new();
        for definition in definitions {
            if definition.searchable && !definition.retired {
                let allowed = visible_clause(context, Some(&definition.id), values);
                if allowed != "false" {
                    defined.entry(allowed).or_default().push(&definition.id);
                }
            }
        }
        if defined.is_empty() {
            return Ok(Search {
                clause: any(&terms),
                entry: None,
            });
        }
        let mut matches = vec![format!(
            "(CASE WHEN s.text IS NOT NULL THEN toLower(s.text) CONTAINS {wanted} ELSE false END)"
        )];
        if let Ok(integer) = term.parse::<i64>() {
            let integer = parameter(values, Value::Int(integer));
            matches.push(format!(
                "(CASE WHEN s.integer IS NOT NULL THEN s.integer={integer} ELSE false END)"
            ));
        }
        if let Ok(flag) = term.parse::<bool>() {
            let flag = parameter(values, Value::Bool(flag));
            matches.push(format!(
                "(CASE WHEN s.flag IS NOT NULL THEN s.flag={flag} ELSE false END)"
            ));
        }
        let matches = matches.join(" OR ");
        let mut entry = None;
        if !narrowed {
            let searched = defined.values().flatten().map(|id| text(*id)).collect();
            let searched = parameter(values, Value::Array(searched));
            let mut found = self.matching(
                &format!(
                    "UNWIND {searched} AS searched MATCH (s:OmCustomValue {{definition_id:searched}}) WHERE {matches} RETURN s.asset_id AS asset"
                ),
                values,
            )?;
            if found.is_empty() {
                return Ok(Search {
                    clause: any(&terms),
                    entry: None,
                });
            }
            if !terms.is_empty() {
                found.append(&mut self.matching(
                    &format!(
                        "{ALL_RESOURCES} WHERE {} RETURN a.asset_id AS asset",
                        any(&terms)
                    ),
                    values,
                )?);
            }
            let found = parameter(values, Value::Array(found.into_iter().map(text).collect()));
            entry = Some(format!(
                "UNWIND {found} AS found_key MATCH (a:OmAsset {{asset_id:found_key}})"
            ));
        }
        for (allowed, definitions) in defined {
            let definitions = parameter(
                values,
                Value::Array(definitions.into_iter().map(text).collect()),
            );
            terms.push(format!(
                "({allowed} AND EXISTS {{ MATCH (s:OmCustomValue {{asset_id:a.asset_id}}) WHERE s.definition_id IN {definitions} AND ({matches}) }})"
            ));
        }
        Ok(Search {
            clause: any(&terms),
            entry,
        })
    }

    /// Looks for this very address and for the blocks that start at it. `narrowed` is as
    /// for a text.
    pub(super) fn address_search(
        &self,
        context: &Context,
        ip: std::net::IpAddr,
        narrowed: bool,
        values: &mut HashMap<String, Value>,
    ) -> Result<Search> {
        let order = parameter(values, text(network::address_order(ip)));
        let literal = parameter(values, text(ip.to_string()));
        let canonical = visible_clause(context, Some("cidr"), values);
        let reference = visible_clause(context, Some("address"), values);
        let entry = if narrowed {
            None
        } else {
            let mut found = self.matching(
                &format!(
                    "MATCH (b:{} {{ip_order:{order}}}) RETURN b.asset_id AS asset",
                    ipam::BLOCK
                ),
                values,
            )?;
            found.append(&mut self.matching(
                &format!(
                    "MATCH (r:OmAddressReference {{address:{literal}}}) RETURN r.asset_id AS asset"
                ),
                values,
            )?);
            let found = parameter(values, Value::Array(found.into_iter().map(text).collect()));
            Some(format!(
                "UNWIND {found} AS found_key MATCH (a:OmAsset {{asset_id:found_key}})"
            ))
        };
        Ok(Search {
            clause: format!(
                "((a.ip_order={order} AND {canonical}) OR (a.address={literal} AND {reference}))"
            ),
            entry,
        })
    }

    fn matching(
        &self,
        statement: &str,
        values: &HashMap<String, Value>,
    ) -> Result<BTreeSet<String>> {
        self.raw(statement, values.clone())?
            .iter()
            .map(|row| string(row, "asset"))
            .collect()
    }
}
