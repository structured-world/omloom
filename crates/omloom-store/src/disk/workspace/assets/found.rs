//! Resources found by the text of their accepted values.
use super::*;

/// Built-in values a search looks into, each with its lower-case text on `a`.
const SEARCHED: [(&str, &str); 4] = [
    ("name", "a.name_sort"),
    ("description", "toLower(a.description)"),
    ("serial", "toLower(a.serial)"),
    ("dns_name", "toLower(a.dns_name)"),
];

/// How a search reaches the resources that match.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// The statement already starts from few resources, each of which is checked.
    Checked,
    /// Every match is needed, once: their keys are read first.
    Collected,
    /// The first matches suffice: they stay inside the statement, which limits them.
    Limited,
}

/// What a search adds to the statement that selects resources as `a`.
pub(super) struct Search {
    /// Holds for the resources that match in a value the caller may read.
    pub(super) clause: String,
    /// Alternatives that together bind every match, absent when the statement keeps its
    /// own start. Those of a limited search may bind the same resource.
    pub(super) entries: Option<Vec<String>>,
}

fn any(terms: &[String]) -> String {
    if terms.is_empty() {
        "false".into()
    } else {
        format!("({})", terms.join(" OR "))
    }
}

impl Tx<'_> {
    /// Looks for `term` in lower case.
    pub(super) fn text_search(
        &self,
        context: &Context,
        term: &str,
        definitions: &[api::Definition],
        reach: Reach,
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
                entries: None,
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
        let all = defined.values().flatten().map(|id| text(*id)).collect();
        let defined: Vec<_> = defined
            .into_iter()
            .map(|(allowed, ids)| {
                let ids = Value::Array(ids.into_iter().map(text).collect());
                (allowed, parameter(values, ids))
            })
            .collect();
        let mut entries = None;
        if reach != Reach::Checked {
            let searched = parameter(values, Value::Array(all));
            let holding = format!(
                "UNWIND {searched} AS searched MATCH (s:OmCustomValue {{definition_id:searched}}) WHERE {matches}"
            );
            if reach == Reach::Limited {
                let permitted: Vec<_> = defined
                    .iter()
                    .map(|(allowed, ids)| format!("({allowed} AND s.definition_id IN {ids})"))
                    .collect();
                let mut alternatives = vec![format!(
                    "{holding} MATCH (a:OmAsset {{asset_id:s.asset_id}}) WHERE {} WITH a",
                    any(&permitted)
                )];
                if !terms.is_empty() {
                    alternatives.push(format!("{ALL_RESOURCES} WHERE {} WITH a", any(&terms)));
                }
                return Ok(Search {
                    clause: "true".into(),
                    entries: Some(alternatives),
                });
            }
            let mut found =
                self.matching(&format!("{holding} RETURN s.asset_id AS asset"), values)?;
            if found.is_empty() {
                return Ok(Search {
                    clause: any(&terms),
                    entries: None,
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
            entries = Some(vec![format!(
                "UNWIND {found} AS found_key MATCH (a:OmAsset {{asset_id:found_key}})"
            )]);
        }
        for (allowed, ids) in defined {
            terms.push(format!(
                "({allowed} AND EXISTS {{ MATCH (s:OmCustomValue {{asset_id:a.asset_id}}) WHERE s.definition_id IN {ids} AND ({matches}) }})"
            ));
        }
        Ok(Search {
            clause: any(&terms),
            entries,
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

/// Looks for this very address and for the blocks that start at it. A block and a
/// reference to an address are of different kinds, so the alternatives never overlap and
/// serve a count as well.
pub(super) fn address_search(
    context: &Context,
    ip: std::net::IpAddr,
    reach: Reach,
    values: &mut HashMap<String, Value>,
) -> Search {
    let order = parameter(values, text(network::address_order(ip)));
    let literal = parameter(values, text(ip.to_string()));
    let canonical = visible_clause(context, Some("cidr"), values);
    let reference = visible_clause(context, Some("address"), values);
    if reach == Reach::Checked {
        return Search {
            clause: format!(
                "((a.ip_order={order} AND {canonical}) OR (a.address={literal} AND {reference}))"
            ),
            entries: None,
        };
    }
    Search {
        clause: "true".into(),
        entries: Some(vec![
            format!(
                "MATCH (a:{} {{ip_order:{order}}}) WHERE {canonical} WITH a",
                ipam::BLOCK
            ),
            format!("MATCH (a:OmAddressReference {{address:{literal}}}) WHERE {reference} WITH a"),
        ]),
    }
}
