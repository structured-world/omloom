//! Resources found by the text of their fields.
use super::{level::*, *};

impl Tx<'_> {
    /// The permitted resources with a readable field among those `matches` binds to `s`.
    pub(super) fn found(&self, read: &LevelRead<'_>, matches: &str) -> Result<Vec<Candidate>> {
        let rows = self.raw(
            &format!("{matches} RETURN s.parent AS key, s.field AS field"),
            read.values.clone(),
        )?;
        let mut fields = HashMap::<String, Vec<String>>::new();
        for row in &rows {
            if let Some(asset) = string(row, "key")?.strip_prefix("asset/") {
                fields
                    .entry(asset.to_owned())
                    .or_default()
                    .push(string(row, "field")?);
            }
        }
        let mut found = Vec::new();
        for candidate in self.candidates_among(read, &fields)? {
            let target = candidate.target()?;
            // A match in a hidden field must not reveal its text.
            if fields[&candidate.asset]
                .iter()
                .any(|field| read.context.field(target, candidate.kind, field, false))
            {
                found.push(candidate);
            }
        }
        Ok(found)
    }
}
