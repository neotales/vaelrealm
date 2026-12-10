import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface LogGroupProps extends AwsConfig {
  name: string;
  /** Omitted means keep logs indefinitely (removes an existing retention policy). */
  retentionInDays?: number;
}
interface State { name: string; arn: string; retentionInDays: number | null }
interface Group { logGroupName: string; arn: string; retentionInDays?: number }

async function describe(p: LogGroupProps): Promise<State | null> {
  let nextToken: string | undefined;
  do {
    const r = await jsonRequest(p, "logs", "DescribeLogGroups", { logGroupNamePrefix: p.name, nextToken }, { awsReadOnly: true });
    requireOk(r);
    const page = r.json as { logGroups: Group[]; nextToken?: string };
    const group = page.logGroups.find((item) => item.logGroupName === p.name);
    if (group)
      return { name: group.logGroupName, arn: group.arn, retentionInDays: group.retentionInDays ?? null };
    nextToken = page.nextToken;
  } while (nextToken);
  return null;
}

async function retention(p: LogGroupProps) {
  requireOk(await jsonRequest(p, "logs", p.retentionInDays === undefined ? "DeleteRetentionPolicy" : "PutRetentionPolicy", {
    logGroupName: p.name, retentionInDays: p.retentionInDays,
  }));
}

/** CloudWatch log group and retention policy; deleting the group removes its logs. */
export function logGroup(fqn: string, props: LogGroupProps) {
  if (props.retentionInDays !== undefined && ![1, 3, 5, 7, 14, 30, 60, 90, 120, 150, 180, 365, 400, 545, 731, 1096, 1827, 2192, 2557, 2922, 3288, 3653].includes(props.retentionInDays))
    throw new Error("Invalid CloudWatch Logs retention period");
  return realm.resource<LogGroupProps, State>(fqn, {
    type: "aws.logGroup", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      requireOk(await jsonRequest(inputs, "logs", "CreateLogGroup", { logGroupName: inputs.name }));
      if (inputs.retentionInDays !== undefined)
        await retention(inputs);
      const outputs = await describe(inputs);
      if (!outputs)
        throw new Error("CloudWatch Logs group missing after create");
      return { outputs };
    },
    async read({ inputs }) {
      const outputs = await describe(inputs);
      return outputs ? { exists: true, outputs } : { exists: false };
    },
    async update({ inputs }) {
      await retention(inputs);
      const outputs = await describe(inputs);
      if (!outputs)
        throw new Error("CloudWatch Logs group missing after update");
      return { outputs };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "logs", "DeleteLogGroup", { logGroupName: inputs.name });
      if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
