import { realm } from "vael:realm";
import { errorIs, request, requireOk, xmlEscape, xmlValue } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface HostedZoneProps extends AwsConfig {
  name: string;
  /** Stable, caller-owned deduplication key; change it when intentionally replacing a zone. */
  callerReference: string;
  comment?: string;
}
interface ZoneState { id: string; name: string; comment: string }
export interface RecordSetProps extends AwsConfig {
  hostedZoneId: string; name: string; type: "A" | "AAAA" | "CNAME" | "TXT" | "MX" | "SRV" | "CAA" | "NS" | "PTR";
  ttl: number; records: string[];
}
interface RecordState { hostedZoneId: string; name: string; type: string; ttl: number; records: string[] }
const base = "/2013-04-01/hostedzone";
const normalize = (name: string) => `${name.replace(/\.$/, "").toLowerCase()}.`;
const zonePath = (id: string) => `${base}/${encodeURIComponent(id.replace(/^\/hostedzone\//, ""))}`;
function zone(text: string): ZoneState {
  const body = xmlValue(text, "HostedZone") ?? "";
  const id = xmlValue(body, "Id");
  const name = xmlValue(body, "Name");
  if (!id || !name)
    throw new Error("Route 53 response missing zone identity");
  return { id: id.replace(/^\/hostedzone\//, ""), name: normalize(name), comment: xmlValue(body, "Comment") ?? "" };
}
async function write(config: AwsConfig, path: string, body: string) {
  const response = await request(config, "route53", path, { method: "POST", headers: { "content-type": "application/xml" }, body });
  requireOk(response);
  return response;
}
/** Own a public hosted zone and its comment; delete refuses non-default records. */
export function hostedZone(fqn: string, props: HostedZoneProps) {
  return realm.resource<HostedZoneProps, ZoneState>(fqn, {
    type: "aws.hostedZone", inputs: props,
    replaceOnChange: ["endpointUrl", "region", "accountId", "name", "callerReference"],
    async create({ inputs }) {
      const r = await write(inputs, base, `<CreateHostedZoneRequest xmlns="https://route53.amazonaws.com/doc/2013-04-01/"><Name>${xmlEscape(inputs.name)}</Name><CallerReference>${xmlEscape(inputs.callerReference)}</CallerReference><HostedZoneConfig><Comment>${xmlEscape(inputs.comment ?? "")}</Comment></HostedZoneConfig></CreateHostedZoneRequest>`);
      return { outputs: zone(r.text) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(inputs, "route53", zonePath(state.id), { method: "GET" });
      if (errorIs(r, "NoSuchHostedZone"))
        return { exists: false };
      requireOk(r);
      return { exists: true, outputs: zone(r.text) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("Hosted zone update requires state");
      return { outputs: zone((await write(inputs, zonePath(state.id), `<UpdateHostedZoneCommentRequest xmlns="https://route53.amazonaws.com/doc/2013-04-01/"><Comment>${xmlEscape(inputs.comment ?? "")}</Comment></UpdateHostedZoneCommentRequest>`)).text) };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const r = await request(inputs, "route53", zonePath(state.id), { method: "DELETE" });
      if (!errorIs(r, "NoSuchHostedZone"))
        requireOk(r);
    },
  });
}
function recordXml(record: RecordState | RecordSetProps): string {
  return `<ResourceRecordSet><Name>${xmlEscape(record.name)}</Name><Type>${xmlEscape(record.type)}</Type><TTL>${record.ttl}</TTL><ResourceRecords>${record.records.map(value => `<ResourceRecord><Value>${xmlEscape(value)}</Value></ResourceRecord>`).join("")}</ResourceRecords></ResourceRecordSet>`;
}
async function findRecord(inputs: RecordSetProps): Promise<RecordState | undefined> {
  const path = `${zonePath(inputs.hostedZoneId)}/rrset?name=${encodeURIComponent(normalize(inputs.name))}&type=${inputs.type}&maxitems=1`;
  const r = await request(inputs, "route53", path, { method: "GET" });
  if (errorIs(r, "NoSuchHostedZone"))
    return undefined;
  requireOk(r);
  const body = /<ResourceRecordSet>([\s\S]*?)<\/ResourceRecordSet>/.exec(r.text)?.[1];
  if (!body || normalize(xmlValue(body, "Name") ?? "") !== normalize(inputs.name) || xmlValue(body, "Type") !== inputs.type)
    return undefined;
  return { hostedZoneId: inputs.hostedZoneId, name: normalize(inputs.name), type: inputs.type, ttl: Number(xmlValue(body, "TTL")), records: [...body.matchAll(/<ResourceRecord>([\s\S]*?)<\/ResourceRecord>/g)].map(match => xmlValue(match[1], "Value") ?? "").sort() };
}
async function change(inputs: RecordSetProps, action: string, record: RecordState | RecordSetProps) {
  await write(inputs, `${zonePath(inputs.hostedZoneId)}/rrset`, `<ChangeResourceRecordSetsRequest xmlns="https://route53.amazonaws.com/doc/2013-04-01/"><ChangeBatch><Changes><Change><Action>${action}</Action>${recordXml(record)}</Change></Changes></ChangeBatch></ChangeResourceRecordSetsRequest>`);
  return { outputs: { hostedZoneId: inputs.hostedZoneId, name: normalize(inputs.name), type: inputs.type, ttl: inputs.ttl, records: [...inputs.records].sort() } };
}
/** Own a simple TTL/value record set, not aliases or routing policies; identity changes replace. */
export function recordSet(fqn: string, props: RecordSetProps) {
  if (!Number.isInteger(props.ttl) || props.ttl < 0 || props.records.length === 0)
    throw new Error("Route 53 records require a nonnegative integer TTL and values");
  return realm.resource<RecordSetProps, RecordState>(fqn, {
    type: "aws.recordSet", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "hostedZoneId", "name", "type"],
    create: ({ inputs }) => change(inputs, "CREATE", inputs),
    async read({ inputs }) {
      const outputs = await findRecord(inputs);
      return outputs ? { exists: true, outputs } : { exists: false };
    },
    update: ({ inputs }) => change(inputs, "UPSERT", inputs),
    async delete({ inputs }) {
      // AWS DELETE requires the current TTL and values, not stale desired values.
      const observed = await findRecord(inputs);
      if (observed)
        await change(inputs, "DELETE", observed);
    },
  });
}
