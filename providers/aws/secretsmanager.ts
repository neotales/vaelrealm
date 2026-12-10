import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface SecretProps extends AwsConfig { name: string; description?: string }
interface State { name: string; arn: string; description?: string }
const missing = (r: Parameters<typeof errorIs>[0]) => errorIs(r, "ResourceNotFoundException");
function state(p: SecretProps, value: unknown): State {
  const result = value as { ARN?: unknown; Description?: unknown } | null;
  if (typeof result?.ARN !== "string")
    throw new Error("Secrets Manager response missing ARN");
  return { name: p.name, arn: result.ARN, description: typeof result.Description === "string" ? result.Description : undefined };
}

/** Declare Secrets Manager metadata only; secret values cannot be sent through this host API. */
export function secret(fqn: string, props: SecretProps) {
  return realm.resource<SecretProps, State>(fqn, {
    type: "aws.secret", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "secretsmanager", "CreateSecret", { Name: inputs.name, Description: inputs.description }); requireOk(r);
      return { outputs: { ...state(inputs, r.json), description: inputs.description } };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "secretsmanager", "DescribeSecret", { SecretId: inputs.name }, { awsReadOnly: true });
      if (missing(r))
        return { exists: false }; requireOk(r);
      const outputs = state(inputs, r.json); return { exists: true, outputs, observedInputs: { description: outputs.description } };
    },
    async update({ inputs }) {
      const r = await jsonRequest(inputs, "secretsmanager", "UpdateSecret", { SecretId: inputs.name, Description: inputs.description ?? "" }); requireOk(r);
      return { outputs: { ...state(inputs, r.json), description: inputs.description } };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "secretsmanager", "DeleteSecret", { SecretId: inputs.name, ForceDeleteWithoutRecovery: true });
      if (!missing(r))
        requireOk(r);
    },
  });
}
