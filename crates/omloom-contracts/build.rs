use prost::Message;
use prost_types::{
    FileDescriptorSet,
    field_descriptor_proto::{Label, Type},
};
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let proto = "../../proto/omloom/v1/contracts.proto";
    println!("cargo:rerun-if-changed={proto}");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let descriptor = out.join("contracts.bin");
    prost_build::Config::new()
        .file_descriptor_set_path(&descriptor)
        .compile_protos(&[proto], &["../../proto"])?;
    let workspace = "../../proto/omloom/v1/workspace.proto";
    println!("cargo:rerun-if-changed={workspace}");
    prost_build::Config::new()
        .extern_path(".omloom.v1", "crate::wire")
        .boxed(".omloom.workspace.v1.Network.parent")
        .boxed(".omloom.workspace.v1.Query.network")
        .boxed(".omloom.workspace.v1.Browse.scope")
        .boxed(".omloom.workspace.v1.Export.selection.query")
        .boxed(".omloom.workspace.v1.SavedView.query")
        .boxed(".omloom.workspace.v1.Address.allocation")
        .boxed(".omloom.workspace.v1.Address.interface")
        .boxed(".omloom.workspace.v1.Reply.result.detail")
        .boxed(".omloom.workspace.v1.Reply.result.vm_placement_review")
        .boxed(".omloom.workspace.v1.HostImport.report")
        .boxed(".omloom.workspace.v1.HostSources.report")
        // Keep the request stack bound; allocate this volume only for an explicit coverage assertion.
        .boxed(".omloom.workspace.v1.PhysicalDefinition.occupancy_coverage")
        .boxed(".omloom.workspace.v1.PhysicalDefinition.rack_grid")
        .boxed(".omloom.workspace.v1.PhysicalDefinition.clearance")
        .boxed(".omloom.workspace.v1.PhysicalMaterial.physical")
        .boxed(".omloom.workspace.v1.PhysicalView.receipt")
        .boxed(".omloom.workspace.v1.PhysicalReplacement.feedback")
        .file_descriptor_set_path(&descriptor)
        .compile_protos(&[workspace], &["../../proto"])?;
    let set = FileDescriptorSet::decode(fs::read(descriptor)?.as_slice())?;
    let messages: Vec<_> = set
        .file
        .iter()
        .flat_map(|file| {
            file.message_type
                .iter()
                .map(move |message| (file.package(), message))
        })
        .collect();
    let mut shapes = String::from("const SHAPES: &[&[Shape]] = &[\n");
    for (_, message) in &messages {
        shapes.push_str("&[\n");
        for field in &message.field {
            let kind = match field.r#type() {
                Type::Message => {
                    let name = field.type_name.as_deref().ok_or("missing type")?;
                    let index = messages
                        .iter()
                        .position(|(package, m)| name == format!(".{package}.{}", m.name()))
                        .ok_or("unknown message")?;
                    format!("Kind::Message({index})")
                }
                Type::String => "Kind::Text".into(),
                Type::Bytes => "Kind::Bytes".into(),
                Type::Uint32 | Type::Sint32 => "Kind::Varint(u32::MAX as u64)".into(),
                Type::Bool => "Kind::Varint(1)".into(),
                Type::Enum => "Kind::Varint(i32::MAX as u64)".into(),
                Type::Uint64 | Type::Sint64 => "Kind::Varint(u64::MAX)".into(),
                _ => return Err("add a preflight rule before using this protobuf type".into()),
            };
            shapes.push_str(&format!(
                "Shape {{ tag: {}, kind: {kind}, repeated: {}, group: {}, max_count: {} }},\n",
                field.number(),
                field.label() == Label::Repeated,
                field.oneof_index.map_or(0, |index| index + 1),
                if (message.name() == "Segment" && field.name() == "participants")
                    || (message.name() == "SegmentMemberships" && field.name() == "targets")
                {
                    127
                } else if message.name() == "EquipmentAlternatives"
                    && matches!(field.name(), "candidates" | "excluded")
                {
                    16
                } else if message.name() == "PowerPathRequirement"
                    && matches!(field.name(), "sources" | "boundaries")
                {
                    8
                } else if message.name() == "NetworkSelection" && field.name() == "sites" {
                    16
                } else if (message.name() == "EvaluateRequirements" && field.name() == "nodes")
                    || (message.name() == "RequirementGroup" && field.name() == "members")
                    || (message.name() == "PhysicalPlan" && field.name() == "steps")
                    || (message.name() == "PhysicalView" && field.name() == "definitions")
                    || (message.name() == "PhysicalCompletion"
                        && matches!(field.name(), "completed_steps" | "not_performed_steps"))
                    || (message.name() == "PhysicalPlan" && field.name() == "materials")
                    || (message.name() == "PhysicalMaterial" && field.name() == "allocations")
                    || (message.name() == "PhysicalReplacement" && field.name() == "endpoints")
                    || (message.name() == "PhysicalEndpointMappings" && field.name() == "pairs")
                    || (message.name() == "PhysicalCableEnd" && field.name() == "channels")
                    || (message.name() == "PhysicalChannelSet" && field.name() == "channels")
                    || (message.name() == "PhysicalDefinition" && field.name() == "channels")
                    || (message.name() == "NetworkLayout" && field.name() == "pins")
                {
                    64
                } else if message.name() == "PhysicalMaterial" && field.name() == "specifications" {
                    12
                } else if message.name() == "PhysicalView"
                    && matches!(
                        field.name(),
                        "occupancy" | "plans" | "positions" | "replacement_quality"
                    )
                {
                    25
                } else if message.name() == "PhysicalView" && field.name() == "items" {
                    256
                } else {
                    0
                }
            ));
        }
        shapes.push_str("],\n");
    }
    shapes.push_str("];");
    let record = messages
        .iter()
        .position(|(package, m)| *package == "omloom.v1" && m.name() == "Record")
        .ok_or("no Record")?;
    shapes.push_str(&format!("\nconst ROOT: usize = {record};\n"));
    let equipment = messages
        .iter()
        .position(|(package, m)| *package == "omloom.v1" && m.name() == "EquipmentClaim")
        .ok_or("no EquipmentClaim")?;
    shapes.push_str(&format!("\nconst EQUIPMENT_ROOT: usize = {equipment};\n"));
    let request = messages
        .iter()
        .position(|(package, m)| *package == "omloom.workspace.v1" && m.name() == "Request")
        .ok_or("no Request")?;
    shapes.push_str(&format!("\nconst WORKSPACE_ROOT: usize = {request};\n"));
    for (package, message) in &messages {
        // Fails compilation if schema growth invalidates the preflight envelope.
        let (module, size) = if *package == "omloom.v1" {
            ("wire", 256)
        } else {
            ("workspace", 512)
        };
        shapes.push_str(&format!(
            "const _: () = assert!(std::mem::size_of::<crate::{module}::{}>() <= {size});\n",
            message.name()
        ));
    }
    fs::write(out.join("shapes.rs"), shapes)?;
    Ok(())
}
