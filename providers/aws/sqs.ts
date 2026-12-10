import { realm } from "vael:realm";
import { errorIs, queryRequest, requireOk, xmlValue } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface SqsQueueProps extends AwsConfig { name: string; attributes?: Record<string, string> }
interface State { name: string; queueUrl: string; attributes?: Record<string, string> }
const missing = (r: Parameters<typeof errorIs>[0]) => errorIs(r, "QueueDoesNotExist", "AWS.SimpleQueueService.NonExistentQueue");
function attributes(values: Record<string, string> = {}) {
  const params: Record<string, string> = {};
  Object.entries(values).forEach(([key, value], i) => { params[`Attribute.${i + 1}.Name`] = key; params[`Attribute.${i + 1}.Value`] = value; });
  return params;
}
async function getUrl(p: SqsQueueProps): Promise<string | null> {
  const r = await queryRequest(p, "sqs", "GetQueueUrl", { QueueName: p.name }, true);
  if (missing(r))
    return null;
  requireOk(r);
  const url = xmlValue(r.text, "QueueUrl");
  if (!url)
    throw new Error("SQS response missing queue URL");
  return url;
}

/** Declare an SQS queue; Query GET reads work during plan/drift. Omitted attributes are unmanaged. */
export function sqsQueue(fqn: string, props: SqsQueueProps) {
  return realm.resource<SqsQueueProps, State>(fqn, {
    type: "aws.sqsQueue", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "attributes.FifoQueue"],
    async create({ inputs }) {
      const r = await queryRequest(inputs, "sqs", "CreateQueue", { QueueName: inputs.name, ...attributes(inputs.attributes) }); requireOk(r);
      const queueUrl = xmlValue(r.text, "QueueUrl");
      if (!queueUrl)
        throw new Error("SQS response missing queue URL");
      return { outputs: { name: inputs.name, queueUrl, attributes: inputs.attributes } };
    },
    async read({ inputs }) {
      const queueUrl = await getUrl(inputs); if (!queueUrl)
        return { exists: false };
      const r = await queryRequest(inputs, "sqs", "GetQueueAttributes", { QueueUrl: queueUrl, "AttributeName.1": "All" }, true);
      if (missing(r))
        return { exists: false }; requireOk(r);
      const attrs: Record<string, string> = {};
      for (const match of r.text.matchAll(/<Attribute>([\s\S]*?)<\/Attribute>/g)) {
        const key = xmlValue(match[1], "Name"); const value = xmlValue(match[1], "Value");
        if (key && value !== undefined)
          attrs[key] = value;
      }
      const observed = Object.fromEntries(Object.keys(inputs.attributes ?? {}).filter((key) => key in attrs).map((key) => [key, attrs[key]]));
      return { exists: true, outputs: { name: inputs.name, queueUrl, attributes: inputs.attributes === undefined ? undefined : observed } };
    },
    async update({ inputs }) {
      const queueUrl = await getUrl(inputs); if (!queueUrl)
        throw new Error("SQS queue does not exist");
      const mutable = { ...inputs.attributes }; delete mutable.FifoQueue;
      if (Object.keys(mutable).length)
        requireOk(await queryRequest(inputs, "sqs", "SetQueueAttributes", { QueueUrl: queueUrl, ...attributes(mutable) }));
      return { outputs: { name: inputs.name, queueUrl, attributes: inputs.attributes } };
    },
    async delete({ inputs }) {
      const queueUrl = await getUrl(inputs); if (!queueUrl)
        return;
      const r = await queryRequest(inputs, "sqs", "DeleteQueue", { QueueUrl: queueUrl }); if (!missing(r))
        requireOk(r);
    },
  });
}
