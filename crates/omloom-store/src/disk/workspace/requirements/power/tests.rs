use super::*;
use omloom_contracts::ids::{AssetId, IncarnationId};

// After a layer exceeds its edge allowance, no omitted edge identifies a
// particular uncertain input. A complete unrelated terminal is not a witness.
#[test]
fn incomplete_layer_does_not_invent_a_witness_to_a_terminal() -> Result<()> {
    let mut budget = Budget::new();
    let mut graph = RecordedGraph::new(&budget);
    for _ in 0..2 {
        let target = AssetRef {
            asset: AssetId::generate(),
            incarnation: IncarnationId::generate(),
        };
        let index = graph.insert(target, &mut budget).ok_or(Error::Limit)?;
        graph.roles.push(index);
        graph.authorized[index] = true;
        graph.complete[index] = true;
    }
    let mut response = api::RequirementResult::default();
    let decision = graph.unknown(core::Reason::Incomplete, &mut response)?;
    assert_eq!(decision, core::Decision::unknown(core::Reason::Incomplete));
    assert!(response.power_paths.is_empty());
    Ok(())
}
