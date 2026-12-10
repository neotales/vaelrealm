import { restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

export interface BigQueryDatasetProps extends RestProps { location?: string; description?: string; labels?: Record<string, string> }
export interface BigQueryTableProps extends RestProps { dataset: string; description?: string; schema: { fields: BigQueryField[] } }
export interface BigQueryField { name: string; type: string; mode?: string; fields?: BigQueryField[] }
const collection = (p: RestProps) => `/bigquery/v2/projects/${encodeURIComponent(p.project)}/datasets`;
const datasetPath = (p: BigQueryDatasetProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
/** Dataset metadata. Location changes replace; deletion refuses a nonempty dataset. */
export function bigQueryDataset(fqn: string, props: BigQueryDatasetProps) {
  return restResource(fqn, "bigQueryDataset", props, {
    service: "bigquery", path: datasetPath, fields: ["location", "description", "labels"], replace: ["location"],
    create: (p) => ({ path: collection(p), json: { datasetReference: { projectId: p.project, datasetId: p.name }, location: p.location, description: p.description, labels: p.labels } }),
    update: (p) => ({ json: { description: p.description, labels: p.labels } }),
    normalize: (s) => ({ ...s, description: s.description ?? "", labels: s.labels ?? {} }),
  });
}
const tables = (p: BigQueryTableProps) => `${collection(p)}/${encodeURIComponent(p.dataset)}/tables`;
const tablePath = (p: BigQueryTableProps) => `${tables(p)}/${encodeURIComponent(p.name)}`;
function normalizeFields(fields: BigQueryField[]): BigQueryField[] {
  return fields.map((field) => ({ ...field, mode: field.mode ?? "NULLABLE", ...(field.fields ? { fields: normalizeFields(field.fields) } : {}) }));
}
/** Table schema changes replace (and lose rows); description changes update in place. */
export function bigQueryTable(fqn: string, props: BigQueryTableProps) {
  const inputs = { ...props, schema: { fields: normalizeFields(props.schema.fields) } };
  return restResource(fqn, "bigQueryTable", inputs, {
    service: "bigquery", path: tablePath, fields: ["description", "schema"], replace: ["dataset", "schema"],
    create: (p) => ({ path: tables(p), json: { tableReference: { projectId: p.project, datasetId: p.dataset, tableId: p.name }, schema: p.schema, description: p.description } }),
    update: (p) => ({ json: { description: p.description } }),
    normalize: (s) => ({ ...s, description: s.description ?? "", schema: { fields: normalizeFields(((s.schema as { fields?: BigQueryField[] })?.fields ?? [])) } }),
  });
}
