import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface SsmParameterProps extends AwsConfig { name: string; value: string | SecretRef; type?: "String" | "StringList" | "SecureString" }
interface State { name: string; version: number }
async function put(p: SsmParameterProps, overwrite: boolean) {
  const r = await jsonRequest(p, "ssm", "PutParameter", { Name: p.name, Value: p.value, Type: p.type ?? "String", Overwrite: overwrite }); requireOk(r);
  return { outputs: { name: p.name, version: (r.json as { Version: number }).Version } };
}
/** Values are never returned in outputs. Use SecretRef for sensitive inputs. GET uses POST-only GetParameter, blocked in plan/drift. */
export function ssmParameter(fqn: string, props: SsmParameterProps) {
  return realm.resource<SsmParameterProps, State>(fqn, {
    type: "aws.ssmParameter", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "type"],
    create: ({ inputs }) => put(inputs, false),
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "ssm", "GetParameter", { Name: inputs.name, WithDecryption: false });
      if (errorIs(r, "ParameterNotFound"))
        return { exists: false }; requireOk(r);
      const parameter = (r.json as { Parameter: { Version: number } }).Parameter;
      return { exists: true, outputs: { name: inputs.name, version: parameter.Version } };
    },
    update: ({ inputs }) => put(inputs, true),
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "ssm", "DeleteParameter", { Name: inputs.name }); if (!errorIs(r, "ParameterNotFound"))
        requireOk(r);
    },
  });
}
