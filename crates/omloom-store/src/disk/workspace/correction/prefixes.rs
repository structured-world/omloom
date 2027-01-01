use super::*;

impl Tx<'_> {
    pub(super) fn prefix_correction_guard(
        &self,
        context: &Context,
        target: AssetRef,
    ) -> Result<()> {
        let row = self.network_facts(target)?.ok_or(Error::Missing)?;
        for field in ["cidr", "address_space", "link_scope", "routing_context"] {
            if row.contains_key(field)
                && !context.field(target, wire::AssetKind::Prefix as i32, field, false)
            {
                return Err(Error::Denied);
            }
        }
        if !context.field(target, wire::AssetKind::Prefix as i32, "network", true) {
            return Err(Error::Denied);
        }
        // Interfaces take part in canonical addresses or address groups. Known
        // addresses join a prefix through MemberOf relations, so nothing else
        // in the address plan can name one.
        self.require_no_physical_reservations(target)
    }

    pub(super) fn merge_prefix_state(
        &mut self,
        context: &Context,
        from: AssetRef,
        to: AssetRef,
    ) -> Result<()> {
        self.prefix_correction_guard(context, from)?;
        self.prefix_correction_guard(context, to)?;
        let source = self.network_facts(from)?.ok_or(Error::Missing)?;
        let mut merged = self.network_facts(to)?.ok_or(Error::Missing)?;
        if source.get("cidr") != merged.get("cidr") {
            return Err(Error::Conflict);
        }
        // The allocation keeps its exact place, changing only its explicit reviewed
        // holder: the duplicate is removed in this same change. No address
        // allocation or provider identity is merged.
        let mut taken = Properties::new();
        for field in [
            "address_space",
            "link_scope",
            "routing_context",
            "allocation",
        ] {
            if let Some(value) = source.get(field) {
                if merged.get(field).is_some_and(|old| old != value) {
                    return Err(Error::Conflict);
                }
                taken.insert(field.into(), value.clone());
            }
        }
        // Canonical prefixes are always exclusive; do not copy a protected source field.
        if taken.contains_key("address_space") {
            taken.insert(
                "sharing".into(),
                text(api::SharedUse::Exclusive.as_str_name()),
            );
        }
        merged.extend(taken.clone());
        self.check_prefix_members(context, to, &merged)?;
        self.add_network_facts(to, taken)
    }
}
