import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface SqsQueueProps extends AwsConfig { name: string; attributes?: Record<string, string> }
interface State { name: string; queueUrl: string; attributes?: Record<string, string> }
const missing = (r: Parameters<typeof errorIs>[0]) => errorIs(r, "QueueDoesNotExist", "AWS.SimpleQueueService.NonExistentQueue");
async function getUrl(p: SqsQueueProps): Promise<string | null> {
  const r = await jsonRequest(p, "sqs", "GetQueueUrl", { QueueName: p.name });
  if (missing(r)) return null;
  requireOk(r);
  const url = (r.json as { QueueUrl?: unknown } | null)?.QueueUrl;
  if (typeof url !== "string" || !url) throw new Error("SQS response missing queue URL");
  return url;
}

/** Declare an SQS queue; FIFO type changes require replacement. */
export function sqsQueue(fqn: string, props: SqsQueueProps) {
  return realm.resource<SqsQueueProps, State>(fqn, {
    type: "aws.sqsQueue", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "attributes.FifoQueue"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "sqs", "CreateQueue", { QueueName: inputs.name, Attributes: inputs.attributes }); requireOk(r);
      const url = (r.json as { QueueUrl?: unknown } | null)?.QueueUrl;
      if (typeof url !== "string" || !url) throw new Error("SQS response missing queue URL");
      return { outputs: { name: inputs.name, queueUrl: url, attributes: inputs.attributes } };
    },
    async read({ inputs }) {
      const url = await getUrl(inputs); if (!url) return { exists: false };
      const r = await jsonRequest(inputs, "sqs", "GetQueueAttributes", { QueueUrl: url, AttributeNames: ["All"] });
      if (missing(r)) return { exists: false }; requireOk(r);
      const attrs = (r.json as { Attributes?: Record<string, string> } | null)?.Attributes ?? {};
      const observed = Object.fromEntries(Object.keys(inputs.attributes ?? {}).filter((key) => key in attrs).map((key) => [key, attrs[key]]));
      return { exists: true, outputs: { name: inputs.name, queueUrl: url, attributes: attrs }, observedInputs: { attributes: observed } };
    },
    async update({ inputs }) {
      const url = await getUrl(inputs); if (!url) throw new Error("SQS queue does not exist");
      if (inputs.attributes && Object.keys(inputs.attributes).length) { const attributes = { ...inputs.attributes }; delete attributes.FifoQueue; if (Object.keys(attributes).length) requireOk(await jsonRequest(inputs, "sqs", "SetQueueAttributes", { QueueUrl: url, Attributes: attributes })); }
      return { outputs: { name: inputs.name, queueUrl: url, attributes: inputs.attributes } };
    },
    async delete({ inputs }) {
      const url = await getUrl(inputs); if (!url) return;
      const r = await jsonRequest(inputs, "sqs", "DeleteQueue", { QueueUrl: url }); if (!missing(r)) requireOk(r);
    },
  });
}
