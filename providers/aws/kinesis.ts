import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface KinesisStreamProps extends AwsConfig { name: string; shardCount?: number }
interface State { name: string; arn: string; shardCount: number }
async function describe(p: KinesisStreamProps): Promise<State | null> {
  const r = await jsonRequest(p, "kinesis", "DescribeStreamSummary", { StreamName: p.name }, { awsReadOnly: true });
  if (errorIs(r, "ResourceNotFoundException"))
    return null;
  requireOk(r);
  const stream = (r.json as { StreamDescriptionSummary: { StreamName: string; StreamARN: string; OpenShardCount: number } }).StreamDescriptionSummary;
  if (!stream?.StreamARN)
    throw new Error("Kinesis response missing stream identity");
  return { name: stream.StreamName, arn: stream.StreamARN, shardCount: stream.OpenShardCount };
}

/** Provisioned Kinesis stream. Shard count changes replace; registered consumers prevent deletion. */
export function kinesisStream(fqn: string, props: KinesisStreamProps) {
  if (!Number.isInteger(props.shardCount ?? 1) || (props.shardCount ?? 1) < 1)
    throw new Error("Kinesis shard count must be a positive integer");
  return realm.resource<KinesisStreamProps, State>(fqn, {
    type: "aws.kinesisStream", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "shardCount"],
    async create({ inputs }) {
      requireOk(await jsonRequest(inputs, "kinesis", "CreateStream", { StreamName: inputs.name, ShardCount: inputs.shardCount ?? 1 }));
      const outputs = await describe(inputs);
      if (!outputs)
        throw new Error("Kinesis stream missing after create");
      return { outputs };
    },
    async read({ inputs }) {
      const outputs = await describe(inputs);
      return outputs ? { exists: true, outputs } : { exists: false };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "kinesis", "DeleteStream", { StreamName: inputs.name, EnforceConsumerDeletion: false });
      if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
