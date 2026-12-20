use super::*;
use crate::disk::workspace::addresses::knowledge::{Outcome, creation_rejection_action};
use wire::RelationKind as R;

impl Store {
    pub(in crate::disk::workspace) fn workspace_prepare_container(
        &self,
        context: &Context,
        request: api::ContainerRecording,
        working: &api::WorkingContext,
    ) -> Result<api::Reply> {
        let tx = self.begin()?;
        let review = tx.container_recording_review(context, &request, working, false)?;
        tx.commit()?;
        Ok(reply(api::reply::Result::ContainerRecordingReview(review)))
    }

    pub(in crate::disk::workspace) fn workspace_record_container(
        &self,
        context: &Context,
        mut request: api::ContainerRecording,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let expected = working.expected.ok_or(Error::Invalid)?;
        // Recovery changes how rejection is settled, not the submitted facts.
        let recover_rejection = core::mem::take(&mut request.recover_rejection);
        let input = request.encode_to_vec();
        let mut rejection = None;
        loop {
            let mut tx = self.begin()?;
            let current = number(&tx.root, "revision")?;
            let restored = tx.root.get("restored") == Some(&Value::Bool(true));
            // A single intervening commit cannot both record and expire its outcome.
            // Older absence and mismatch do not disclose another actor's activity.
            let unavailable = || {
                if restored {
                    Error::RecoveryRequired
                } else if current.checked_sub(expected) == Some(1) {
                    Error::AttemptNotCommitted(None)
                } else {
                    Error::AttemptOutcomeUnavailable
                }
            };
            if let Some(result) = tx
                .creation_outcome_with_mismatch(
                    context,
                    working,
                    &input,
                    Outcome::Revision("container-recording"),
                    unavailable,
                )
                .map_err(|error| match error {
                    // Matched outcome whose targets can no longer be disclosed.
                    Error::Missing | Error::Denied | Error::Conflict => {
                        Error::AttemptOutcomeUnavailable
                    }
                    other => other,
                })?
            {
                return Ok(reply(api::reply::Result::Mutation(result)));
            }
            if restored {
                return Err(Error::RecoveryRequired);
            }
            if current > expected {
                return Err(unavailable());
            }
            if let Some((cause, action)) = rejection {
                if current != expected {
                    return Err(Error::Conflict);
                }
                // Closing an attempt changes no inventory. Workload relation
                // authority permits abandonment even after runtime-rights loss.
                let source = parse_target(request.source.as_ref())?;
                let item = tx.recording_source(context, source)?;
                let workload = tx
                    .recording_workload(context, source, item.kind, request.workload.as_ref())?
                    .ok_or(Error::Invalid)?;
                tx.recording_endpoint(context, workload, K::Workload)?;
                // Retain the bounded rejection atomically with the revision fence.
                // A full detail budget can still close the attempt without a receipt.
                if let Some(action) = action {
                    match tx.save_rejected_creation_outcome(
                        context,
                        working,
                        &input,
                        action,
                        now,
                        Outcome::Revision("container-recording"),
                    ) {
                        Ok(()) => {}
                        Err(Error::Limit) => {
                            self.db
                                .rollback_transaction(tx.id.take().ok_or(Error::Corrupt)?)?;
                            rejection = Some((cause, None));
                            continue;
                        }
                        Err(error) => return Err(error),
                    }
                }
                tx.changed = true;
                tx.commit()?;
                return Err(Error::AttemptNotCommitted(Some(Box::new(cause))));
            }
            let admission = (|| {
                let targets = tx.apply_container_recording(context, &mut request, working, now)?;
                tx.save_creation_outcome(
                    context,
                    working,
                    &input,
                    &targets,
                    now,
                    Outcome::Revision("container-recording"),
                )?;
                Ok(targets)
            })();
            match admission {
                Ok(targets) => return Ok(mutation(tx.commit()?, targets)),
                Err(cause) => {
                    if !recover_rejection {
                        return Err(Error::Rejected(Box::new(cause)));
                    }
                    let Some(action) = creation_rejection_action(&cause) else {
                        return Err(Error::Rejected(Box::new(cause)));
                    };
                    // Admission may have staged inventory writes before rejecting.
                    // Roll back before opening the transaction that can close the attempt.
                    self.db
                        .rollback_transaction(tx.id.take().ok_or(Error::Corrupt)?)?;
                    rejection = Some((cause, Some(action)));
                }
            }
        }
    }
}

impl Tx<'_> {
    fn apply_container_recording(
        &mut self,
        context: &Context,
        request: &mut api::ContainerRecording,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<Vec<wire::AssetRef>> {
        let review = self.container_recording_review(context, request, working, true)?;
        let workload = parse_target(request.workload.as_ref())?;
        let runtime = parse_target(request.runtime.as_ref())?;
        if review
            .workload
            .as_ref()
            .and_then(|item| item.target.as_ref())
            != request.workload.as_ref()
            || review
                .runtime
                .as_ref()
                .and_then(|item| item.target.as_ref())
                != request.runtime.as_ref()
            || review
                .existing
                .as_ref()
                .and_then(|item| item.target.as_ref())
                != request.existing.as_ref()
        {
            return Err(Error::Conflict);
        }
        let instance = if let Some(existing) = request.existing.as_ref() {
            let existing = parse_target(Some(existing))?;
            self.record_container_binding(context, workload, existing, R::Contains, now)?;
            existing
        } else {
            let instance = self.workspace_write(
                context,
                api::Write {
                    kind: K::Container as i32,
                    changes: core::mem::take(&mut request.fields),
                    ..Default::default()
                },
                now,
            )?;
            self.attach_created(
                context,
                instance,
                K::Container,
                Some((workload, R::Contains, false)),
                now,
            )?;
            instance
        };
        // An existing match may retain its immutable runtime namespace after unlinking.
        self.record_container_binding(context, instance, runtime, R::RunsOn, now)?;
        let mut targets = vec![target_wire(instance)];
        if request.retire_old {
            let old = review.old.ok_or(Error::Invalid)?;
            let reference = parse_target(old.target.as_ref())?;
            self.workspace_write(
                context,
                api::Write {
                    target: old.target,
                    kind: K::Container as i32,
                    expected: Some(old.revision),
                    changes: vec![wire::Field {
                        name: "lifecycle".into(),
                        value: Some(field::Value::Text(
                            wire::AssetLifecycle::Retired.as_str_name().into(),
                        )),
                    }],
                    ..Default::default()
                },
                now,
            )?;
            targets.push(target_wire(reference));
        }
        Ok(targets)
    }
    fn container_recording_review(
        &self,
        context: &Context,
        request: &api::ContainerRecording,
        working: &api::WorkingContext,
        mutation: bool,
    ) -> Result<api::ContainerRecordingReview> {
        let selection = self.selection(context, working, mutation)?;
        let source = parse_target(request.source.as_ref())?;
        selection.contains(source, self)?;
        let item = self.recording_source(context, source)?;
        // Context preparation starts before any instance facts have been entered.
        // The ordinary asset writer rejects an empty creation at admission.
        let mut seen = BTreeSet::new();
        for field in &request.fields {
            if !matches!(
                field.name.as_str(),
                "name" | "description" | "runtime_object_id" | "runtime_lifetime" | "image_digest"
            ) || !seen.insert(field.name.as_str())
            {
                return Err(Error::Invalid);
            }
            self.validate_field(K::Container as i32, field)?;
        }
        let workload =
            self.recording_workload(context, source, item.kind, request.workload.as_ref())?;
        let old = (item.kind == K::Container as i32).then_some(item);
        let runtime = if let Some(runtime) = request.runtime.as_ref() {
            Some(parse_target(Some(runtime))?)
        } else if old.is_some() {
            match self.container_binding(context, source, R::RunsOn, false) {
                Ok(Some(runtime)) => Some(runtime),
                Ok(None) => self.recording_runtime(context, workload)?,
                Err(Error::Missing | Error::Denied) => None,
                Err(error) => return Err(error),
            }
        } else {
            self.recording_runtime(context, workload)?
        };
        let workload_item = workload
            .map(|target| self.recording_endpoint(context, target, K::Workload))
            .transpose()?;
        let runtime_item = runtime
            .map(|target| self.recording_endpoint(context, target, K::SoftwareInstallation))
            .transpose()?;
        if let Some(runtime) = runtime {
            if !context.field(
                runtime,
                K::SoftwareInstallation as i32,
                "installation_kind",
                false,
            ) {
                return Err(Error::Denied);
            }
            if self
                .software_value(runtime, Changes::Partial(&[]), "installation_kind")?
                .as_deref()
                != Some(wire::InstallationKind::ContainerRuntime.as_str_name())
            {
                return Err(Error::Invalid);
            }
        }
        if mutation {
            if let Some(workload) = workload {
                selection.contains(workload, self)?;
            }
            if let Some(runtime) = runtime {
                selection.contains(runtime, self)?;
            }
        }
        let existing = if let Some(runtime) = runtime {
            self.recorded_runtime_instance(runtime, &request.fields)?
        } else {
            None
        };
        let existing_item = if let Some(existing) = existing {
            if mutation && existing == source && old.is_some() {
                return Err(Error::Conflict);
            }
            let collision = |error| match error {
                Error::Missing | Error::Denied => Error::Conflict,
                other => other,
            };
            let mut item = self
                .recording_endpoint(context, existing, K::Container)
                .map_err(collision)?;
            for name in CONTAINER_IDENTITY {
                if !context.field(existing, item.kind, name, false) {
                    return Err(Error::Conflict);
                }
            }
            if mutation {
                selection.contains(existing, self).map_err(collision)?;
            }
            let owner = self
                .container_binding(context, existing, R::Contains, true)
                .map_err(collision)?;
            if owner.is_some() && owner != workload {
                return Err(Error::Conflict);
            }
            let bound_runtime = self
                .container_binding(context, existing, R::RunsOn, false)
                .map_err(collision)?;
            if bound_runtime.is_some() && bound_runtime != runtime {
                return Err(Error::Conflict);
            }
            if let Some(row) = self.get(&format!("{}/intent/lifecycle", asset_key(existing)))? {
                let lifecycle = inventory::read_field(&row)?;
                // Exact identity does not make an explicitly retired or disposed
                // instance a current replacement. Its lifecycle needs separate correction.
                if mutation
                    && matches!(lifecycle.value.as_ref(), Some(field::Value::Text(value)) if matches!(wire::AssetLifecycle::from_str_name(value), Some(wire::AssetLifecycle::Retired | wire::AssetLifecycle::Disposed)))
                {
                    return Err(Error::Conflict);
                }
                if context.field(existing, item.kind, "lifecycle", false) {
                    item.fields.push(lifecycle);
                }
            }
            Some(item)
        } else {
            None
        };
        let retire_allowed =
            old.is_some() && context.field(source, K::Container as i32, "lifecycle", true);
        if request.retire_old && !retire_allowed {
            return Err(Error::Denied);
        }
        Ok(api::ContainerRecordingReview {
            revision: number(&self.root, "revision")?,
            workload: workload_item,
            runtime: runtime_item,
            old,
            existing: existing_item,
            retire_allowed,
        })
    }

    fn recording_runtime(
        &self,
        context: &Context,
        workload: Option<AssetRef>,
    ) -> Result<Option<AssetRef>> {
        let Some(workload) = workload else {
            return Ok(None);
        };
        match self.container_binding(context, workload, R::RunsOn, false) {
            Ok(runtime) => Ok(runtime),
            // An inaccessible default is not needed to select another permitted runtime.
            Err(Error::Missing | Error::Denied) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn recording_source(&self, context: &Context, source: AssetRef) -> Result<api::Item> {
        let item = self.placement_item(context, source)?;
        if !matches!(K::try_from(item.kind), Ok(K::Workload | K::Container))
            || !context.field(source, item.kind, "relations", false)
        {
            return Err(Error::Denied);
        }
        Ok(item)
    }

    fn recording_workload(
        &self,
        context: &Context,
        source: AssetRef,
        kind: i32,
        requested: Option<&wire::AssetRef>,
    ) -> Result<Option<AssetRef>> {
        let owner = if kind == K::Container as i32 {
            self.container_binding(context, source, R::Contains, true)?
        } else {
            Some(source)
        };
        let requested = requested
            .map(|value| parse_target(Some(value)))
            .transpose()?;
        if owner.is_some() && requested.is_some() && owner != requested {
            return Err(Error::Conflict);
        }
        Ok(owner.or(requested))
    }

    fn recording_endpoint(
        &self,
        context: &Context,
        target: AssetRef,
        kind: K,
    ) -> Result<api::Item> {
        let item = self.placement_item(context, target)?;
        if item.kind != kind as i32 || !context.can_edit_relations(target, item.kind) {
            return Err(Error::Denied);
        }
        Ok(item)
    }

    fn container_binding(
        &self,
        context: &Context,
        target: AssetRef,
        kind: R,
        incoming: bool,
    ) -> Result<Option<AssetRef>> {
        let key = asset_key(target);
        let query = if incoming {
            "MATCH (a:OmRow {key:$key})<-[:OmRelationTo]-(r:OmRow) WHERE r.kind=$kind RETURN properties(r) AS p LIMIT 2"
        } else {
            "MATCH (a:OmRow {key:$key})-[:OmRelationFrom]->(r:OmRow) WHERE r.kind=$kind RETURN properties(r) AS p LIMIT 2"
        };
        let rows = self.query(
            query,
            params([("key", text(key)), ("kind", int(kind as u64)?)]),
        )?;
        if rows.len() > 1 {
            return Err(Error::Conflict);
        }
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let relation = inventory::relation_projection(row)?;
        let endpoint = parse_target(if incoming {
            relation.from.as_ref()
        } else {
            relation.to.as_ref()
        })?;
        let item = self.placement_item(context, endpoint)?;
        if !context.field(endpoint, item.kind, "relations", false) {
            return Err(Error::Denied);
        }
        Ok(Some(endpoint))
    }

    fn record_container_binding(
        &mut self,
        context: &Context,
        from: AssetRef,
        to: AssetRef,
        kind: R,
        now: u64,
    ) -> Result<()> {
        let (subject, other, incoming) = if kind == R::Contains {
            (to, from, true)
        } else {
            (from, to, false)
        };
        let existing = self.container_binding(context, subject, kind, incoming)?;
        if existing == Some(other) {
            return Ok(());
        }
        if existing.is_some() {
            return Err(Error::Conflict);
        }
        let from_row = self.visible_asset(context, from)?;
        let to_row = self.visible_asset(context, to)?;
        if !context.can_edit_relations(from, number(&from_row, "kind")? as i32)
            || !context.can_edit_relations(to, number(&to_row, "kind")? as i32)
        {
            return Err(Error::Denied);
        }
        let relation = wire::Relation {
            relation_id: RelationId::generate().to_string(),
            from: Some(target_wire(from)),
            to: Some(target_wire(to)),
            kind: kind as i32,
            revision: 1,
            authority_id: self.workspace_authority()?,
        };
        self.save_typed_relation(&relation, None, &context.actor, now)?;
        Ok(())
    }
}
