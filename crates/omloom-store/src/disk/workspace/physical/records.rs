//! Record types of the physical plan and of what is installed now, with the facts
//! that more than one of them holds.
use super::*;
use crate::disk::{
    stored::INCARNATION,
    table::{Column, Table, Type, table},
};

/// One allocated box, whole or absent.
pub(super) const VOLUME: &[Column] = &[
    Column::new("x_start", Type::Int),
    Column::new("x_length", Type::Int),
    Column::new("y_start", Type::Int),
    Column::new("y_length", Type::Int),
    Column::new("z_start", Type::Int),
    Column::new("z_length", Type::Int),
];
pub(super) const CHANNELS: Column = Column::new("channels", Type::Ints);
/// A connector declaration is compared whole, its profile together with its role.
pub(super) const MATING: Column = Column::new("mating", Type::Bytes);
/// Where a declared physical fact comes from.
pub(super) const BASIS: Column = Column::new("basis", Type::Text);

/// What is declared about a physical thing, whether it is in the inventory or only
/// required by a plan.
pub(super) const PROFILE: &[Column] = &[
    CHANNELS,
    MATING,
    Column::new("component_kind", Type::Int),
    Column::new("assembly_kind", Type::Int),
    Column::new("max_mass_g", Type::Int),
    Column::new("demand_mw", Type::Int),
    Column::new("capacity_mw", Type::Int),
    Column::new("cooling_mw", Type::Int),
    Column::new("cooling_capacity_mw", Type::Int),
    Column::new("mounting", Type::Text),
    Column::new("clearance", Type::Ints),
    Column::new("coverage", Type::Ints),
    Column::new("rack_grid", Type::Bytes),
    Column::new("power_sources_complete", Type::Flag),
];

/// Present once the work is settled; the record then leaves with age.
pub(super) const SETTLED: &[Column] = &[
    Column::new("at", Type::Int),
    Column::new("pinned", Type::Flag),
];
pub(super) fn plan_class(row: &Properties) -> Result<Class> {
    Ok(if settled(row) {
        Class::Detail
    } else {
        Class::Inventory
    })
}
pub(super) fn settled(row: &Properties) -> bool {
    row.contains_key("at")
}

/// The reported physical profile of one resource.
pub(in crate::disk) static DEFINITION: Table = table!(
    "OmPhysicalDefinition",
    "asset_id",
    |_| Ok(Class::Inventory),
    &[INCARNATION, BASIS.required()],
    PROFILE,
    VOLUME,
);

/// Reported geometry of one accepted relation; the relation itself says what is where.
pub(in crate::disk) static POSE: Table = table!(
    "OmPhysicalPose",
    "relation_id",
    |_| Ok(Class::Inventory),
    &[
        Column::new("actor", Type::Text).required(),
        Column::new("revision", Type::Int).required(),
    ],
    VOLUME,
);

pub(in crate::disk) static PLAN: Table = table!(
    "OmPhysicalPlan",
    "plan_id",
    plan_class,
    &[
        Column::new("actor", Type::Text).required().indexed(),
        Column::new("name", Type::Text).required(),
        Column::new("state", Type::Int).required(),
        Column::new("revision", Type::Int).required(),
        // A plan whose parts already left with age is told apart from a broken one.
        Column::new("step_count", Type::Int).required(),
        Column::new("material_count", Type::Int).required(),
        Column::new("reserved_until", Type::Int),
        Column::new("discrepancy", Type::Text),
    ],
    SETTLED,
);

/// The plan a part of it belongs to.
pub(super) const PLAN_ID: Column = Column::new("plan_id", Type::Text).required().indexed();

/// One step of a plan, keyed by the plan and its place there. References to
/// resources name the exact life they were made for.
pub(in crate::disk) static STEP: Table = table!(
    "OmPhysicalStep",
    "step_id",
    plan_class,
    &[
        PLAN_ID,
        Column::new("action", Type::Text).required(),
        Column::new("state", Type::Int).required(),
        Column::new("control", Type::Bytes),
        // The part that is placed, comes in, or is the wired cable.
        Column::new("item", Type::Text),
        // Where it goes; the port for a wiring step.
        Column::new("destination", Type::Text),
        // A part that is still only required by the plan.
        Column::new("material", Type::Int),
        Column::new("unit", Type::Int),
        // What a replacement takes out and where it came from.
        Column::new("previous", Type::Text),
        Column::new("source", Type::Text),
        // The relation the step was decided on.
        Column::new("previous_binding", Type::Text),
        Column::new("previous_binding_revision", Type::Int),
        Column::new("endpoints", Type::Bytes),
        Column::new("feedback", Type::Bytes),
        Column::new("end_key", Type::Text),
        Column::new("intent", Type::Int),
        Column::new("outcome", Type::Text),
        Column::new("expected_end_revision", Type::Int),
        Column::new("after_step", Type::Int),
        Column::new("result_revision", Type::Int),
        Column::new("previous_intended_port", Type::Text),
    ],
    VOLUME,
    SETTLED,
);

/// Space a reserved step holds in one enclosure. The step itself says how much.
pub(in crate::disk) static RESERVATION: Table = table!(
    "OmPhysicalReservation",
    "step_id",
    |_| Ok(Class::Pending),
    &[ENCLOSURE_ID],
);
pub(super) const ENCLOSURE_ID: Column =
    Column::new("enclosure_id", Type::Text).required().indexed();

pub(super) fn step_id(plan: &str, index: usize) -> String {
    format!("{plan}/{index}")
}

pub(super) fn write_reference(
    row: &mut Properties,
    name: &str,
    value: Option<&wire::AssetRef>,
) -> Result<()> {
    if let Some(value) = value {
        let target = parse_target(Some(value))?;
        row.insert(name.into(), text(network::identity(target)));
    }
    Ok(())
}
pub(super) fn read_reference(row: &Properties, name: &str) -> Result<Option<wire::AssetRef>> {
    row.get(name)
        .map(|value| {
            network::groups::reference(value.as_str().ok_or(Error::Corrupt)?).map(target_wire)
        })
        .transpose()
}
pub(super) fn optional(row: &Properties, name: &str) -> Result<Option<u64>> {
    row.get(name).map(|_| number(row, name)).transpose()
}

pub(in crate::disk) static TABLES: [&Table; 15] = [
    &DEFINITION,
    &POSE,
    &PLAN,
    &STEP,
    &RESERVATION,
    &reservations::PART_HOLD,
    &reservations::POSITION_HOLD,
    &reservations::CABLE_END_HOLD,
    &positions::POSITION,
    &cables::CABLE_END,
    &availability::OFFER,
    &materials::MATERIAL,
    &materials::SPECIFICATION,
    &materials::ALLOCATION,
    &reviews::QUALITY,
];

/// A settled plan leaves before its parts, so that none is listed that cannot be read.
pub(in crate::disk) static DETAILS: [(&str, &Table); 6] = [
    ("plan", &PLAN),
    ("plan-step", &STEP),
    ("plan-material", &materials::MATERIAL),
    ("plan-material-specification", &materials::SPECIFICATION),
    ("plan-material-allocation", &materials::ALLOCATION),
    ("replacement-quality", &reviews::QUALITY),
];
