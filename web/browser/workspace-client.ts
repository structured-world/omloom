import type { Request, Route } from '@playwright/test';
import { GrpcWebFetchTransport } from '@protobuf-ts/grpcweb-transport';
import { whenHostIsFree } from '../src/services/busy-host';
import * as m from './messages';

type Leaf = bigint | number | string | boolean | null | undefined | Uint8Array;
type Members<Union> = Union extends { oneofKind: infer Kind extends string }
  ? { [Name in Kind]: Union[Name & keyof Union] }
  : never;
type Merged<Union> = (Union extends unknown ? (member: Union) => void : never) extends (
  member: infer All,
) => void
  ? All
  : never;
/**
 * A received message as a test reads it: the test knows which member and which
 * optional field the server must answer with, and fails on reading another one.
 */
export type Received<T> = [T] extends [Leaf]
  ? T
  : [T] extends [readonly (infer Item)[]]
    ? Received<Item>[]
    : [T] extends [{ oneofKind: string | undefined }]
      ? { oneofKind: T['oneofKind'] } & {
          [Name in keyof Merged<Members<T>>]: Received<Merged<Members<T>>[Name]>;
        }
      : { [Name in keyof T]-?: Received<Exclude<T[Name], undefined>> };

export type Command = m.Request['command'];
export type Result = Received<m.Reply['result']>;

/** A field that holds plain text. */
export const textField = (name: string, text: string) =>
  m.Field.create({ name, value: { oneofKind: 'text', text } });

/** The outer size of a body in micrometres, one exact measurement for each side. */
export const sizeFields = (basis: string, size: Record<'width' | 'height' | 'depth', bigint>) =>
  Object.entries(size).map(([name, measured]) =>
    m.Field.create({
      name,
      value: {
        oneofKind: 'equipment',
        equipment: m.EquipmentClaim.create({
          basis,
          assertion: {
            oneofKind: 'quantity',
            quantity: { lower: measured, upper: measured, unit: 'mm', scale: 3 },
          },
        }),
      },
    }),
  );

/** A stretch of one axis in micrometres. */
export const extent = (lengthUm: bigint, startUm = 0n) => ({ startUm, lengthUm });

/** What a resource holds in a named field. */
export const valueOf = (fields: Received<m.Field>[], name: string) =>
  fields.find((field) => field.name === name)?.value;
export function textOf(fields: (m.Field | Received<m.Field>)[], name: string) {
  const value = fields.find((field) => field.name === name)?.value;
  return value?.oneofKind === 'text' ? value.text : undefined;
}

/** The message of a gRPC-Web body, which starts with a flag and its length. */
export const framed = (body: Buffer) => body.subarray(5, 5 + body.readUInt32BE(1));

/** The request a page sent, decoded; pages send no call without a body. */
export function sentRequest(sent: Route | Request) {
  const request = 'request' in sent ? sent.request() : sent;
  const body = request.postDataBuffer();
  if (!body) throw Error(`No message was sent to ${request.url()}`);
  return m.Request.fromBinary(framed(body));
}

export function workspaceClient(url: string) {
  const transport = new GrpcWebFetchTransport({ baseUrl: url, format: 'binary' });
  const [method] = m.Workspace.methods;
  async function call(command: Command, working: Partial<m.WorkingContext>) {
    const request = m.Request.create({ command, working });
    // A page under test may hold every place of the host for a moment, as for any other client.
    const { response } = await whenHostIsFree(
      async () => await transport.unary(method, request, transport.mergeOptions()),
    );
    return (response as m.Reply).result as unknown as Result;
  }
  async function revision() {
    // Browsing counts nothing, so that a large fixture does not slow down its own creation.
    const query = m.Query.create({ view: m.View.OVERVIEW, levelOnly: true, limit: 1 });
    return (await call({ oneofKind: 'browse', browse: m.Browse.create({ query }) }, {})).browsePage
      .revision;
  }
  async function rpc(command: Command, focus?: m.AssetRef) {
    return call(command, { expected: await revision(), ...(focus && { focus }) });
  }
  async function read(command: Command, focus?: m.AssetRef) {
    return call(command, focus ? { focus } : {});
  }
  /** Records a resource that has only a name, inside its parent when one is given. */
  async function create(kind: m.AssetKind, name: string, parent?: m.AssetRef) {
    const write = m.Write.create({
      kind,
      ...(parent && { parent }),
      changes: [textField('name', name)],
    });
    return (await rpc({ oneofKind: 'write', write }, parent)).mutation.targets[0];
  }
  return { m, rpc, read, revision, create };
}
