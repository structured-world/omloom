import { AssetKind, display, type model } from './api';

const COMPARABLE = [
  AssetKind.DEVICE,
  AssetKind.VIRTUAL_MACHINE,
  AssetKind.SOFTWARE_INSTALLATION,
  AssetKind.INTERFACE,
];
export const HOST_KINDS = [AssetKind.DEVICE, AssetKind.VIRTUAL_MACHINE];

/** The collector saw an execution host, but not whether it is a device or a virtual machine. */
export function unclassified(finding: model.HostFinding): boolean {
  return finding.kind === AssetKind.UNSPECIFIED && finding.key === 'hardware';
}
/** Whether possible matches of this finding can be compared by recorded evidence. */
export function comparable(finding: model.HostFinding): boolean {
  return unclassified(finding) || COMPARABLE.includes(finding.kind);
}
export function findingName(finding: model.HostFinding | undefined): string {
  return display(finding?.fields.find((field) => field.name === 'name'));
}
