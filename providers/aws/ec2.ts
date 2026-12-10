import { realm } from "vael:realm";
import { errorIs, queryRequest, requireOk, xmlValue } from "./client.ts";
import type { AwsConfig } from "./client.ts";

interface Named extends AwsConfig { /** Managed Name tag, default empty. */ name?: string }
export interface VpcProps extends Named { cidrBlock: string }
export interface SubnetProps extends Named { vpcId: string; cidrBlock: string; availabilityZone: string }
export interface SecurityGroupProps extends Named { vpcId: string; groupName: string; description: string }
export interface Ec2InstanceProps extends Named { imageId: string; instanceType: string; subnetId: string }
interface State { id: string; name: string; [key: string]: string }
interface Spec<P> {
  type: string; create: string; describe: string; remove: string; idTag: string; idParam: string;
  fields: Record<string, string>; params(inputs: P): Record<string, string>;
  missing: string;
}
function outputs<P>(text: string, spec: Spec<P>): State {
  const id = xmlValue(text, spec.idTag);
  if (!id)
    throw new Error("EC2 response missing resource identity");
  const tags = xmlValue(text, "tagSet") ?? "";
  let name = "";
  for (const match of tags.matchAll(/<item>([\s\S]*?)<\/item>/g)) {
    if (xmlValue(match[1], "key") === "Name")
      name = xmlValue(match[1], "value") ?? "";
  }
  const state: State = { id, name };
  for (const [key, tag] of Object.entries(spec.fields)) {
    const value = xmlValue(text, tag);
    if (value === undefined)
      throw new Error("EC2 response missing managed field");
    state[key] = value;
  }
  return state;
}
async function describe<P extends Named>(inputs: P, state: State, spec: Spec<P>) {
  const r = await queryRequest(inputs, "ec2", spec.describe, { [`${spec.idParam}.1`]: state.id }, true);
  if (errorIs(r, spec.missing))
    return undefined;
  requireOk(r);
  if (!xmlValue(r.text, spec.idTag))
    return undefined;
  if (spec.type === "ec2Instance" && xmlValue(xmlValue(r.text, "instanceState") ?? "", "name") === "terminated")
    return undefined;
  return outputs(r.text, spec);
}
async function nameTag(inputs: Named, id: string) {
  requireOk(await queryRequest(inputs, "ec2", "CreateTags", { "ResourceId.1": id, "Tag.1.Key": "Name", "Tag.1.Value": inputs.name ?? "" }));
}
function resource<P extends Named>(fqn: string, props: P, spec: Spec<P>) {
  return realm.resource<P, State>(fqn, {
    type: `aws.${spec.type}`, inputs: props,
    replaceOnChange: ["endpointUrl", "region", "accountId", ...Object.keys(spec.fields)],
    // A running instance's type cannot be repaired by tagging. Recreate on
    // drift rather than persisting a foreign launch configuration as success.
    driftPolicy: spec.type === "ec2Instance" ? "recreate" : "autofix",
    async create({ inputs }) {
      const r = await queryRequest(inputs, "ec2", spec.create, spec.params(inputs));
      requireOk(r);
      const id = xmlValue(r.text, spec.idTag);
      if (!id)
        throw new Error("EC2 create response missing resource identity");
      await nameTag(inputs, id);
      const observed = await describe(inputs, { id, name: "" }, spec);
      if (!observed)
        throw new Error("EC2 resource unavailable after creation");
      return { outputs: observed };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const observed = await describe(inputs, state, spec);
      return observed ? { exists: true, outputs: observed } : { exists: false };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("EC2 update requires state");
      await nameTag(inputs, state.id);
      const observed = await describe(inputs, state, spec);
      if (!observed)
        throw new Error("EC2 resource unavailable after update");
      return { outputs: observed };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const key = spec.type === "ec2Instance" ? "InstanceId.1" : spec.idParam;
      const r = await queryRequest(inputs, "ec2", spec.remove, { [key]: state.id });
      if (!errorIs(r, spec.missing))
        requireOk(r);
    },
  });
}
/** Own an IPv4 VPC and its Name tag, not routing or DNS attributes; CIDR changes replace. */
export function vpc(fqn: string, props: VpcProps) {
  return resource(fqn, props, {
    type: "vpc", create: "CreateVpc", describe: "DescribeVpcs", remove: "DeleteVpc", idTag: "vpcId", idParam: "VpcId",
    fields: { cidrBlock: "cidrBlock" }, missing: "InvalidVpcID.NotFound", params: inputs => ({ CidrBlock: inputs.cidrBlock }),
  });
}
/** Own a subnet and its Name tag; VPC, CIDR and availability-zone changes replace. */
export function subnet(fqn: string, props: SubnetProps) {
  return resource(fqn, props, {
    type: "subnet", create: "CreateSubnet", describe: "DescribeSubnets", remove: "DeleteSubnet", idTag: "subnetId", idParam: "SubnetId",
    fields: { vpcId: "vpcId", cidrBlock: "cidrBlock", availabilityZone: "availabilityZone" }, missing: "InvalidSubnetID.NotFound",
    params: inputs => ({ VpcId: inputs.vpcId, CidrBlock: inputs.cidrBlock, AvailabilityZone: inputs.availabilityZone }),
  });
}
/** Own a security group's identity and Name tag, not ingress/egress rules; immutable changes replace. */
export function securityGroup(fqn: string, props: SecurityGroupProps) {
  return resource(fqn, props, {
    type: "securityGroup", create: "CreateSecurityGroup", describe: "DescribeSecurityGroups", remove: "DeleteSecurityGroup", idTag: "groupId", idParam: "GroupId",
    fields: { vpcId: "vpcId", groupName: "groupName", description: "groupDescription" }, missing: "InvalidGroup.NotFound",
    params: inputs => ({ VpcId: inputs.vpcId, GroupName: inputs.groupName, GroupDescription: inputs.description }),
  });
}
/** Own one EC2 instance and its Name tag; launch changes or any drift replace; destroy terminates. */
export function ec2Instance(fqn: string, props: Ec2InstanceProps) {
  return resource(fqn, props, {
    type: "ec2Instance", create: "RunInstances", describe: "DescribeInstances", remove: "TerminateInstances", idTag: "instanceId", idParam: "InstanceId",
    fields: { imageId: "imageId", instanceType: "instanceType", subnetId: "subnetId" }, missing: "InvalidInstanceID.NotFound",
    params: inputs => ({ ImageId: inputs.imageId, InstanceType: inputs.instanceType, SubnetId: inputs.subnetId, MinCount: "1", MaxCount: "1" }),
  });
}
