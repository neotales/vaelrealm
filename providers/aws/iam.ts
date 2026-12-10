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

export interface IamUserProps extends AwsConfig { name: string; path?: string }
export interface IamPolicyProps extends AwsConfig { name: string; document: Record<string, unknown> }
export interface IamRolePolicyAttachmentProps extends AwsConfig { roleName: string; policyArn: string }
interface UserState { name: string; arn: string; path: string }
interface PolicyState { name: string; arn: string; document: Record<string, unknown> }
function userOutputs(text: string): UserState {
  const name = xmlValue(text, "UserName");
  const arn = xmlValue(text, "Arn");
  const path = xmlValue(text, "Path");
  if (!name || !arn || !path)
    throw new Error("IAM response missing user identity");
  return { name, arn, path };
}
function policyDocument(text: string): Record<string, unknown> {
  const value = xmlValue(text, "Document");
  if (!value)
    throw new Error("IAM response missing policy document");
  return JSON.parse(value.trim().startsWith("{") ? value : decodeURIComponent(value));
}
async function readPolicy(inputs: IamPolicyProps, arn: string): Promise<PolicyState | undefined> {
  const r = await queryRequest(inputs, "iam", "GetPolicy", { PolicyArn: arn }, true);
  if (errorIs(r, "NoSuchEntity"))
    return undefined;
  requireOk(r);
  const name = xmlValue(r.text, "PolicyName");
  const version = xmlValue(r.text, "DefaultVersionId");
  if (!name || !version)
    throw new Error("IAM response missing policy identity");
  const document = await queryRequest(inputs, "iam", "GetPolicyVersion", { PolicyArn: arn, VersionId: version }, true);
  requireOk(document);
  return { name, arn, document: policyDocument(document.text) };
}
async function pruneVersions(inputs: AwsConfig, arn: string) {
  const r = await queryRequest(inputs, "iam", "ListPolicyVersions", { PolicyArn: arn }, true);
  requireOk(r);
  for (const member of r.text.matchAll(/<member>([\s\S]*?)<\/member>/g)) {
    if (xmlValue(member[1], "IsDefaultVersion") === "false") {
      const id = xmlValue(member[1], "VersionId");
      if (!id)
        throw new Error("IAM response missing policy version identity");
      requireOk(await queryRequest(inputs, "iam", "DeletePolicyVersion", { PolicyArn: arn, VersionId: id }));
    }
  }
}
/** Own a credential-free IAM user and path; renames replace; attached policies/keys must be removed first. */
export function iamUser(fqn: string, props: IamUserProps) {
  return realm.resource<IamUserProps, UserState>(fqn, {
    type: "aws.iamUser", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "path"],
    async create({ inputs }) {
      const r = await queryRequest(inputs, "iam", "CreateUser", { UserName: inputs.name, Path: inputs.path ?? "/" });
      requireOk(r);
      return { outputs: userOutputs(r.text) };
    },
    async read({ inputs }) {
      const r = await queryRequest(inputs, "iam", "GetUser", { UserName: inputs.name }, true);
      if (errorIs(r, "NoSuchEntity"))
        return { exists: false };
      requireOk(r);
      return { exists: true, outputs: userOutputs(r.text) };
    },
    async delete({ inputs }) {
      const r = await queryRequest(inputs, "iam", "DeleteUser", { UserName: inputs.name });
      if (!errorIs(r, "NoSuchEntity"))
        requireOk(r);
    },
  });
}
/** Own a customer policy and all versions; updates set a new default and prune nondefaults; detach before deletion. */
export function iamPolicy(fqn: string, props: IamPolicyProps) {
  return realm.resource<IamPolicyProps, PolicyState>(fqn, {
    type: "aws.iamPolicy", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await queryRequest(inputs, "iam", "CreatePolicy", { PolicyName: inputs.name, PolicyDocument: JSON.stringify(inputs.document) });
      requireOk(r);
      const arn = xmlValue(r.text, "Arn");
      if (!arn)
        throw new Error("IAM response missing policy ARN");
      return { outputs: { name: inputs.name, arn, document: inputs.document } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const observed = await readPolicy(inputs, state.arn);
      return observed ? { exists: true, outputs: observed } : { exists: false };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("IAM policy update requires state");
      await pruneVersions(inputs, state.arn);
      requireOk(await queryRequest(inputs, "iam", "CreatePolicyVersion", { PolicyArn: state.arn, PolicyDocument: JSON.stringify(inputs.document), SetAsDefault: "true" }));
      await pruneVersions(inputs, state.arn);
      const observed = await readPolicy(inputs, state.arn);
      if (!observed)
        throw new Error("IAM policy disappeared after update");
      return { outputs: observed };
    },
    async delete({ inputs, state }) {
      if (!state || !await readPolicy(inputs, state.arn))
        return;
      await pruneVersions(inputs, state.arn);
      requireOk(await queryRequest(inputs, "iam", "DeletePolicy", { PolicyArn: state.arn }));
    },
  });
}
/** Own one role-to-managed-policy edge only; role/policy changes detach then reattach. */
export function iamRolePolicyAttachment(fqn: string, props: IamRolePolicyAttachmentProps) {
  return realm.resource<IamRolePolicyAttachmentProps, { roleName: string; policyArn: string }>(fqn, {
    type: "aws.iamRolePolicyAttachment", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "roleName", "policyArn"],
    async create({ inputs }) {
      requireOk(await queryRequest(inputs, "iam", "AttachRolePolicy", { RoleName: inputs.roleName, PolicyArn: inputs.policyArn }));
      return { outputs: { roleName: inputs.roleName, policyArn: inputs.policyArn } };
    },
    async read({ inputs }) {
      let marker: string | undefined;
      const seen = new Set<string>();
      do {
        const r = await queryRequest(inputs, "iam", "ListAttachedRolePolicies", { RoleName: inputs.roleName, ...(marker ? { Marker: marker } : {}) }, true);
        if (errorIs(r, "NoSuchEntity"))
          return { exists: false };
        requireOk(r);
        if ([...r.text.matchAll(/<PolicyArn>([\s\S]*?)<\/PolicyArn>/g)].some(match => xmlValue(match[0], "PolicyArn") === inputs.policyArn))
          return { exists: true, outputs: { roleName: inputs.roleName, policyArn: inputs.policyArn } };
        if (xmlValue(r.text, "IsTruncated") !== "true")
          return { exists: false };
        marker = xmlValue(r.text, "Marker");
        if (!marker || seen.has(marker))
          throw new Error("IAM attachment pagination did not advance");
        seen.add(marker);
      } while (marker);
      return { exists: false };
    },
    async delete({ inputs }) {
      const r = await queryRequest(inputs, "iam", "DetachRolePolicy", { RoleName: inputs.roleName, PolicyArn: inputs.policyArn });
      if (!errorIs(r, "NoSuchEntity"))
        requireOk(r);
    },
  });
}
