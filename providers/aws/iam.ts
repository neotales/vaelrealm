import { realm } from "vael:realm";
import { errorIs, queryRequest, requireOk, xmlValue } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface IamRoleProps extends AwsConfig { name: string; assumeRolePolicy: Record<string, unknown> }
interface State { name: string; arn: string; assumeRolePolicy: Record<string, unknown> }
function outputs(text: string, name: string, assumeRolePolicy: Record<string, unknown>): State {
  const arn = xmlValue(text, "Arn");
  if (!arn)
    throw new Error("IAM response missing role ARN");
  return { name, arn, assumeRolePolicy };
}
/** Manage an IAM role and its trust policy; attached policies must be removed before deletion. */
export function iamRole(fqn: string, props: IamRoleProps) {
  return realm.resource<IamRoleProps, State>(fqn, {
    type: "aws.iamRole", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await queryRequest(inputs, "iam", "CreateRole", { RoleName: inputs.name, AssumeRolePolicyDocument: JSON.stringify(inputs.assumeRolePolicy) }); requireOk(r);
      return { outputs: outputs(r.text, inputs.name, inputs.assumeRolePolicy) };
    },
    async read({ inputs }) {
      const r = await queryRequest(inputs, "iam", "GetRole", { RoleName: inputs.name }, true);
      if (errorIs(r, "NoSuchEntity"))
        return { exists: false }; requireOk(r);
      const policy = xmlValue(r.text, "AssumeRolePolicyDocument");
      if (!policy)
        throw new Error("IAM response missing trust policy");
      return { exists: true, outputs: outputs(r.text, inputs.name, JSON.parse(policy.trim().startsWith("{") ? policy : decodeURIComponent(policy))) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("IAM update requires state");
      requireOk(await queryRequest(inputs, "iam", "UpdateAssumeRolePolicy", { RoleName: inputs.name, PolicyDocument: JSON.stringify(inputs.assumeRolePolicy) }));
      return { outputs: { ...state, assumeRolePolicy: inputs.assumeRolePolicy } };
    },
    async delete({ inputs }) {
      const r = await queryRequest(inputs, "iam", "DeleteRole", { RoleName: inputs.name }); if (!errorIs(r, "NoSuchEntity"))
        requireOk(r);
    },
  });
}
