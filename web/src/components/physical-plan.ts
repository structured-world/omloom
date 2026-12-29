import type { AssetRef } from '../generated/omloom/v1/contracts';
import {
  PhysicalStepState as State,
  type PhysicalPlacement,
  type PhysicalPlan,
  type PhysicalStep,
} from '../generated/omloom/v1/workspace';
import { key } from './api';

export const MAX_STEPS = 64;

/** The actual equipment of a placement: chosen directly, or received for the requested unit. */
export function placementTarget(
  plan: PhysicalPlan | undefined,
  placement: PhysicalPlacement,
): AssetRef | undefined {
  const { material } = placement;
  if (!material) return placement.item;
  return plan?.materials[material.material]?.allocations.find(
    (allocation) => allocation.unit === material.unit,
  )?.item;
}
export function placementKey({ material, item }: PhysicalPlacement) {
  return material ? `material/${material.material}/${material.unit}` : key(item);
}
export function stepSubject(plan: PhysicalPlan, { action }: PhysicalStep): AssetRef | undefined {
  switch (action.oneofKind) {
    case 'placement':
      return placementTarget(plan, action.placement);
    case 'replacement':
      return action.replacement.replacement ?? action.replacement.previous;
    case 'wiring':
      return action.wiring.cable;
    default:
      return undefined;
  }
}
/** Work whose outcome nobody has reported yet. */
export function outstanding(state: State) {
  return state !== State.RECORDED && state !== State.NOT_PERFORMED;
}

/** Removes a step and moves the links to later steps; refuses while another step depends on it. */
export function dropStep(plan: PhysicalPlan, index: number): boolean {
  const wiredAfter = ({ action }: PhysicalStep) =>
    action.oneofKind === 'wiring' && action.wiring.basis.oneofKind === 'afterStep'
      ? action.wiring.basis
      : undefined;
  if (
    plan.steps.some(
      (step) =>
        step.control?.after.some((link) => link.step === index) ||
        wiredAfter(step)?.afterStep === index,
    )
  )
    return false;
  plan.steps.splice(index, 1);
  for (const step of plan.steps) {
    for (const link of step.control?.after ?? []) if (link.step > index) link.step--;
    const basis = wiredAfter(step);
    if (basis && basis.afterStep > index) basis.afterStep--;
  }
  return true;
}
