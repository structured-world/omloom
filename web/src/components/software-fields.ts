import { FieldType } from '../generated/omloom/v1/workspace';
import { InstallationKind, WorkloadKind, AssetLifecycle } from '../generated/omloom/v1/contracts';

function choices(values: Record<number, string>, prefix: string): string[] {
  return Object.entries(values)
    .filter(([n]) => Number(n) > 0)
    .map(([, name]) => `${prefix}${name}`);
}
const text = { type: FieldType.TEXT, choices: [] as string[] };
const date = { ...text, type: FieldType.DATE };
const integer = { ...text, type: FieldType.INTEGER };
const choice = (values: Record<number, string>, prefix: string) => ({
  type: FieldType.CHOICE,
  choices: choices(values, prefix),
});

/** The message catalog names every one of them. */
const definitions = {
  cpu_model: text,
  logical_cpus: integer,
  visible_memory_bytes: integer,
  publisher: text,
  raw_name: text,
  normalization_basis: text,
  version: text,
  raw_version: text,
  edition: text,
  architecture: text,
  artifact_digest: text,
  installation_kind: choice(InstallationKind, 'INSTALLATION_KIND_'),
  installation_scope: text,
  workload_kind: choice(WorkloadKind, 'WORKLOAD_KIND_'),
  compose_project: text,
  compose_service: text,
  compose_files: text,
  working_directory: text,
  repository_reference: text,
  source_revision: text,
  dockerfile_path: text,
  invocation_reference: text,
  image_digest: text,
  runtime_object_id: text,
  runtime_lifetime: text,
  lifecycle: choice(AssetLifecycle, 'ASSET_LIFECYCLE_'),
  warranty_until: date,
  support_until: date,
  contract_reference: text,
  purpose: text,
  supplier: text,
  model: text,
  purchase_reference: text,
  lifecycle_date: date,
  disposal_reference: text,
};
type SoftwareField = keyof typeof definitions;
const isSoftwareField = (id: string): id is SoftwareField => Object.hasOwn(definitions, id);

export function softwareFields(allowed: string[] = Object.keys(definitions)) {
  return allowed.filter(isSoftwareField).map((id) => ({ id, ...definitions[id], advanced: false }));
}
export function softwareChoiceLabel(id: string, value: string): string {
  if (!isSoftwareField(id) || !definitions[id].choices.includes(value)) return value;
  return value
    .replace(/^(INSTALLATION_KIND_|WORKLOAD_KIND_|ASSET_LIFECYCLE_)/, '')
    .toLowerCase()
    .replaceAll('_', ' ');
}
