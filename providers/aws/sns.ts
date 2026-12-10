import { realm } from "vael:realm";
import { errorIs, queryRequest, requireOk, xmlValue } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface SnsTopicProps extends AwsConfig { name: string }
interface State { name: string; arn: string }
const arn = (p: SnsTopicProps) => `arn:aws:sns:${p.region}:${p.accountId ?? "000000000000"}:${p.name}`;

/** Manage topic existence. SNS attributes and subscriptions are not managed. */
export function snsTopic(fqn: string, props: SnsTopicProps) {
  return realm.resource<SnsTopicProps, State>(fqn, {
    type: "aws.snsTopic", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await queryRequest(inputs, "sns", "CreateTopic", { Name: inputs.name }); requireOk(r);
      const topicArn = xmlValue(r.text, "TopicArn");
      if (!topicArn)
        throw new Error("SNS response missing topic ARN");
      return { outputs: { name: inputs.name, arn: topicArn } };
    },
    async read({ inputs, state }) {
      const topicArn = state?.arn ?? arn(inputs);
      const r = await queryRequest(inputs, "sns", "GetTopicAttributes", { TopicArn: topicArn }, true);
      if (errorIs(r, "NotFound"))
        return { exists: false }; requireOk(r);
      return { exists: true, outputs: { name: inputs.name, arn: topicArn } };
    },
    async delete({ inputs, state }) {
      const r = await queryRequest(inputs, "sns", "DeleteTopic", { TopicArn: state?.arn ?? arn(inputs) });
      if (!errorIs(r, "NotFound"))
        requireOk(r);
    },
  });
}
