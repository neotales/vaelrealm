import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface CognitoUserPoolProps extends AwsConfig { name: string; mfaConfiguration?: "OFF" | "OPTIONAL" | "ON" }
export interface CognitoUserPoolClientProps extends AwsConfig { userPoolId: string; name: string }
interface Pool { Id: string; Name: string; Arn: string; MfaConfiguration?: string }
interface PoolClient { ClientId: string; UserPoolId: string; ClientName: string }
function poolOutputs(pool: Pool) {
  if (!pool?.Id || !pool.Arn || !pool.Name)
    throw new Error("Cognito response missing pool identity");
  return { id: pool.Id, name: pool.Name, arn: pool.Arn, mfaConfiguration: pool.MfaConfiguration ?? "OFF" };
}
function clientOutputs(client: PoolClient) {
  if (!client?.ClientId || !client.UserPoolId || !client.ClientName)
    throw new Error("Cognito response missing client identity");
  return { id: client.ClientId, userPoolId: client.UserPoolId, name: client.ClientName };
}
/** Own pool name/MFA configuration, not users or schema; name changes replace and destroy removes users. */
export function cognitoUserPool(fqn: string, props: CognitoUserPoolProps) {
  return realm.resource<CognitoUserPoolProps, ReturnType<typeof poolOutputs>>(fqn, {
    type: "aws.cognitoUserPool", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "cognito-idp", "CreateUserPool", { PoolName: inputs.name, MfaConfiguration: inputs.mfaConfiguration ?? "OFF" });
      requireOk(r);
      return { outputs: poolOutputs((r.json as { UserPool: Pool }).UserPool) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await jsonRequest(inputs, "cognito-idp", "DescribeUserPool", { UserPoolId: state.id }, { awsReadOnly: true });
      if (errorIs(r, "ResourceNotFoundException"))
        return { exists: false };
      requireOk(r);
      return { exists: true, outputs: poolOutputs((r.json as { UserPool: Pool }).UserPool) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("Cognito pool update requires state");
      requireOk(await jsonRequest(inputs, "cognito-idp", "UpdateUserPool", { UserPoolId: state.id, MfaConfiguration: inputs.mfaConfiguration ?? "OFF" }));
      // Real AWS returns no pool from UpdateUserPool; use Describe for authoritative outputs.
      const r = await jsonRequest(inputs, "cognito-idp", "DescribeUserPool", { UserPoolId: state.id }, { awsReadOnly: true });
      requireOk(r);
      return { outputs: poolOutputs((r.json as { UserPool: Pool }).UserPool) };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const r = await jsonRequest(inputs, "cognito-idp", "DeleteUserPool", { UserPoolId: state.id });
      if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
/** Own a public (no generated secret) pool client and its name; pool changes replace. */
export function cognitoUserPoolClient(fqn: string, props: CognitoUserPoolClientProps) {
  return realm.resource<CognitoUserPoolClientProps, ReturnType<typeof clientOutputs>>(fqn, {
    type: "aws.cognitoUserPoolClient", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "userPoolId"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "cognito-idp", "CreateUserPoolClient", { UserPoolId: inputs.userPoolId, ClientName: inputs.name, GenerateSecret: false });
      requireOk(r);
      return { outputs: clientOutputs((r.json as { UserPoolClient: PoolClient }).UserPoolClient) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await jsonRequest(inputs, "cognito-idp", "DescribeUserPoolClient", { UserPoolId: inputs.userPoolId, ClientId: state.id }, { awsReadOnly: true });
      if (errorIs(r, "ResourceNotFoundException"))
        return { exists: false };
      requireOk(r);
      return { exists: true, outputs: clientOutputs((r.json as { UserPoolClient: PoolClient }).UserPoolClient) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("Cognito client update requires state");
      const r = await jsonRequest(inputs, "cognito-idp", "UpdateUserPoolClient", { UserPoolId: inputs.userPoolId, ClientId: state.id, ClientName: inputs.name });
      requireOk(r);
      return { outputs: clientOutputs((r.json as { UserPoolClient: PoolClient }).UserPoolClient) };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const r = await jsonRequest(inputs, "cognito-idp", "DeleteUserPoolClient", { UserPoolId: inputs.userPoolId, ClientId: state.id });
      if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
