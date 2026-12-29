import { Request, type HostReport } from '../generated/omloom/v1/workspace';
import { preflightMessage } from '../codec';

/**
 * Native file envelope only. This never supplies a working context or grants.
 * A refused file is named by a code, like the codec does; the form words it.
 */
export function readHostReport(bytes: Uint8Array): HostReport {
  // Reserve 1152 of the RPC's 4096 field visits for 128 matched selections,
  // 128 scope roots, focus and section selectors before creating any objects.
  preflightMessage(bytes, Request, 262144, 2944);
  const request = Request.fromBinary(bytes, { readUnknownField: 'throw' });
  if (request.command.oneofKind !== 'hostImport' || !request.command.hostImport.report) {
    throw Error('NotHostReport');
  }
  const report = request.command.hostImport.report;
  if (
    report.version !== 1 ||
    report.findings.length > 128 ||
    report.observedAt <= 0n ||
    report.observedAt > 8640000000000000n
  ) {
    throw Error('UnsupportedReport');
  }
  return report;
}
