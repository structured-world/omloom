import { GrpcWebFetchTransport } from '@protobuf-ts/grpcweb-transport';
import * as m from './messages';

type Leaf = bigint | number | string | boolean | null | undefined | Uint8Array;
type Members<Union> = Union extends { oneofKind: infer Kind extends string } ? { [Name in Kind]: Union[Name & keyof Union] } : never;
type Merged<Union> = (Union extends unknown ? (member: Union) => void : never) extends (member: infer All) => void ? All : never;
/**
 * A received message as a test reads it: the test knows which member and which
 * optional field the server must answer with, and fails on reading another one.
 */
export type Received<T> = [T] extends [Leaf] ? T
  : [T] extends [readonly (infer Item)[]] ? Received<Item>[]
  : [T] extends [{ oneofKind: string | undefined }]
    ? { oneofKind: T['oneofKind'] } & { [Name in keyof Merged<Members<T>>]: Received<Merged<Members<T>>[Name]> }
    : { [Name in keyof T]-?: Received<Exclude<T[Name], undefined>> };

export type Command = m.Request['command'];
export type Result = Received<m.Reply['result']>;

export async function workspaceClient(url: string) {
  const transport = new GrpcWebFetchTransport({ baseUrl: url, format: 'binary' });
  const [method] = m.Workspace.methods;
  async function call(command: Command, working: Partial<m.WorkingContext>) {
    const { response } = await transport.unary(method!, m.Request.create({ command, working }), transport.mergeOptions());
    return (response as m.Reply).result as unknown as Result;
  }
  async function revision() {
    return (await call({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) }, {})).page.revision;
  }
  async function rpc(command: Command, focus?: m.AssetRef) {
    return call(command, { expected: await revision(), ...focus && { focus } });
  }
  async function read(command: Command, focus?: m.AssetRef) {
    return call(command, focus ? { focus } : {});
  }
  return { m, rpc, read, revision };
}
