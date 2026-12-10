import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface DynamoTableProps extends AwsConfig {
  name: string;
  attributeDefinitions: Array<{ AttributeName: string; AttributeType: "S" | "N" | "B" }>;
  keySchema: Array<{ AttributeName: string; KeyType: "HASH" | "RANGE" }>;
}
interface State { name: string; arn: string; status: string }
function outputs(json: unknown): State {
  const table = (json as { TableDescription?: Record<string, string>; Table?: Record<string, string> }).TableDescription ?? (json as { Table: Record<string, string> }).Table;
  if (!table?.TableArn || !table.TableName)
    throw new Error("DynamoDB response missing table identity");
  return { name: table.TableName, arn: table.TableArn, status: table.TableStatus };
}
/** PAY_PER_REQUEST table. DescribeTable uses POST and is blocked during plan/drift. Schema changes replace. */
export function dynamoTable(fqn: string, props: DynamoTableProps) {
  return realm.resource<DynamoTableProps, State>(fqn, {
    type: "aws.dynamoTable", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "attributeDefinitions", "keySchema"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "dynamodb", "CreateTable", { TableName: inputs.name, AttributeDefinitions: inputs.attributeDefinitions, KeySchema: inputs.keySchema, BillingMode: "PAY_PER_REQUEST" }); requireOk(r);
      return { outputs: outputs(r.json) };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "dynamodb", "DescribeTable", { TableName: inputs.name });
      if (errorIs(r, "ResourceNotFoundException"))
        return { exists: false }; requireOk(r);
      const table = (r.json as { Table: { AttributeDefinitions: DynamoTableProps["attributeDefinitions"]; KeySchema: DynamoTableProps["keySchema"] } }).Table;
      return { exists: true, outputs: outputs(r.json), observedInputs: { attributeDefinitions: table.AttributeDefinitions, keySchema: table.KeySchema } };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "dynamodb", "DeleteTable", { TableName: inputs.name }); if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
