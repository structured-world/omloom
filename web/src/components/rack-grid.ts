import {
  PhysicalRackDirection as Direction,
  type PhysicalRackGrid,
} from '../generated/omloom/v1/workspace';

export type RackProblem = 'count' | 'direction' | 'range' | 'unit' | 'height' | 'outside';

/** Names what is wrong; the form that caught it owns the words. */
export class RackGridError extends Error {
  readonly reason: RackProblem;
  constructor(reason: RackProblem) {
    super(reason);
    this.reason = reason;
  }
}

const pitch = 44450n;
const half = 22225n;
const min = -(1n << 63n);
const max = (1n << 63n) - 1n;
const MAX_UINT32 = 0xffffffff;

export function railGrid(grid: PhysicalRackGrid) {
  if (
    !Number.isInteger(grid.unitCount) ||
    grid.unitCount < 1 ||
    !Number.isInteger(grid.firstUnit) ||
    grid.firstUnit < 1 ||
    grid.firstUnit + grid.unitCount - 1 > MAX_UINT32
  )
    throw new RackGridError('count');
  if (grid.direction !== Direction.TOP_DOWN && grid.direction !== Direction.BOTTOM_UP)
    throw new RackGridError('direction');
  const end = grid.topUm + BigInt(grid.unitCount) * pitch;
  if (grid.topUm < min || end > max) throw new RackGridError('range');
  return {
    start: grid.topUm,
    end,
    first: BigInt(grid.firstUnit) * 2n,
    halves: BigInt(grid.unitCount) * 2n,
  };
}
/** Reads "7" or "7.5" as a number of half units. */
export function halfUnits(unit: string) {
  if (!/^[1-9][0-9]{0,9}(\.5)?$/.test(unit)) throw new RackGridError('unit');
  return BigInt(unit.split('.')[0]!) * 2n + (unit.endsWith('.5') ? 1n : 0n);
}
function heightInHalves(height: bigint) {
  if (height <= 0n) throw new RackGridError('height');
  return height / half + (height % half === 0n ? 0n : 1n);
}
function printed(halves: bigint) {
  return `${halves / 2n}${halves % 2n === 0n ? '' : '.5'}`;
}

// The U editor proposes a conservative half-U allocation, not invented body dimensions.
export function rackAllocation(grid: PhysicalRackGrid, unit: string, height: bigint) {
  const rail = railGrid(grid);
  const offset = halfUnits(unit) - rail.first;
  const length = heightInHalves(height) * half;
  if (offset < 0n || offset * half + length > rail.end - rail.start)
    throw new RackGridError('outside');
  return {
    startUm:
      grid.direction === Direction.TOP_DOWN
        ? rail.start + offset * half
        : rail.end - offset * half - length,
    lengthUm: length,
  };
}
/** Without a sourced grid, units are geometric offsets from the top of the usable space. */
export function offsetAllocation(topUm: bigint, unit: string, height: bigint) {
  return { startUm: topUm + (halfUnits(unit) - 2n) * half, lengthUm: height };
}
export function rackUnitAt(grid: PhysicalRackGrid, y: bigint, height: bigint) {
  const rail = railGrid(grid);
  if (y < rail.start || y >= rail.end) return undefined;
  const offset = (y - rail.start) / half;
  const position =
    grid.direction === Direction.TOP_DOWN
      ? rail.first + offset
      : rail.first + rail.halves - offset - heightInHalves(height);
  if (position < rail.first) return undefined;
  const unit = printed(position);
  rackAllocation(grid, unit, height);
  return unit;
}
export function adjacentRackUnit(
  grid: PhysicalRackGrid,
  unit: string,
  height: bigint,
  up: boolean,
) {
  const delta = (grid.direction === Direction.TOP_DOWN ? up : !up) ? -2n : 2n;
  const position = halfUnits(unit) + delta;
  if (position < 2n) throw new RackGridError('outside');
  const next = printed(position);
  rackAllocation(grid, next, height);
  return next;
}
