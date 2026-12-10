import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface DynamoTableProps extends AwsConfig {
  name: string;
  attributeDefinitions: Array<{ AttributeName: string; AttributeType: "S" | "N" | "B" }>;
  keySchema: Array<{ AttributeName: string; KeyType: "HASH" | "RANGE" }>;
}
interface Table {
  TableName: string; TableArn: string; TableStatus: string;
  AttributeDefinitions: DynamoTableProps["attributeDefinitions"];
  KeySchema: DynamoTableProps["keySchema"];
}
interface State {
  name: string; arn: string; status: string;
  attributeDefinitions: DynamoTableProps["attributeDefinitions"];
  keySchema: DynamoTableProps["keySchema"];
}
function outputs(json: unknown): State {
  const table = (json as { TableDescription?: Table; Table?: Table }).TableDescription ?? (json as { Table: Table }).Table;
  if (!table?.TableArn || !table.TableName)
    throw new Error("DynamoDB response missing table identity");
  return { name: table.TableName, arn: table.TableArn, status: table.TableStatus,
    attributeDefinitions: [...table.AttributeDefinitions].sort((a, b) => a.AttributeName.localeCompare(b.AttributeName)),
    keySchema: [...table.KeySchema].sort((a, b) => a.KeyType.localeCompare(b.KeyType)),
  };
}
/** PAY_PER_REQUEST table. Explicit read-only DescribeTable is plan-safe. Schema changes replace. */
export function dynamoTable(fqn: string, props: DynamoTableProps) {
  return realm.resource<DynamoTableProps, State>(fqn, {
    type: "aws.dynamoTable", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "attributeDefinitions", "keySchema"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "dynamodb", "CreateTable", { TableName: inputs.name, AttributeDefinitions: inputs.attributeDefinitions, KeySchema: inputs.keySchema, BillingMode: "PAY_PER_REQUEST" }); requireOk(r);
      return { outputs: outputs(r.json) };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "dynamodb", "DescribeTable", { TableName: inputs.name }, { awsReadOnly: true });
      if (errorIs(r, "ResourceNotFoundException"))
        return { exists: false }; requireOk(r);
      return { exists: true, outputs: outputs(r.json) };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "dynamodb", "DeleteTable", { TableName: inputs.name }); if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
