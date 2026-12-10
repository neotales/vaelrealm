import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface EcsClusterProps extends AwsConfig { name: string }
export interface EcsTaskDefinitionProps extends AwsConfig {
  family: string;
  /** Only name/image/essential are managed; environment, credentials and runtime fields are not outputs. */
  containerDefinitions: Array<{ name: string; image: string; essential?: boolean }>;
}
export interface EcsServiceProps extends AwsConfig { name: string; cluster: string; taskDefinition: string; desiredCount: number }
interface Cluster { clusterName: string; clusterArn: string; status: string }
interface Task { taskDefinitionArn: string; family: string; status: string; containerDefinitions: EcsTaskDefinitionProps["containerDefinitions"] }
interface Service { serviceName: string; serviceArn: string; clusterArn: string; taskDefinition: string; desiredCount: number; status: string }
function clusterOutputs(cluster: Cluster) {
  if (!cluster?.clusterArn || !cluster.clusterName)
    throw new Error("ECS response missing cluster identity");
  return { name: cluster.clusterName, arn: cluster.clusterArn };
}
function taskOutputs(task: Task) {
  if (!task?.taskDefinitionArn || !task.family || !Array.isArray(task.containerDefinitions))
    throw new Error("ECS response missing task identity");
  return { arn: task.taskDefinitionArn, family: task.family, containerDefinitions: task.containerDefinitions.map(container => ({ name: container.name, image: container.image, essential: container.essential ?? true })) };
}
function serviceOutputs(service: Service) {
  if (!service?.serviceArn || !service.serviceName)
    throw new Error("ECS response missing service identity");
  return { name: service.serviceName, arn: service.serviceArn, cluster: service.clusterArn, taskDefinition: service.taskDefinition, desiredCount: service.desiredCount };
}
/** Own cluster existence, not tasks, settings or capacity providers; renames replace. */
export function ecsCluster(fqn: string, props: EcsClusterProps) {
  return realm.resource<EcsClusterProps, ReturnType<typeof clusterOutputs>>(fqn, {
    type: "aws.ecsCluster", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "CreateCluster", { clusterName: inputs.name });
      requireOk(r);
      return { outputs: clusterOutputs((r.json as { cluster: Cluster }).cluster) };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "DescribeClusters", { clusters: [inputs.name] }, { awsReadOnly: true });
      requireOk(r);
      const body = r.json as { clusters: Cluster[]; failures?: Array<{ reason: string }> };
      if (body.failures?.some(failure => failure.reason !== "MISSING"))
        throw new Error("ECS cluster read failed");
      const cluster = body.clusters.find(value => value.clusterName === inputs.name);
      return cluster && cluster.status !== "INACTIVE" ? { exists: true, outputs: clusterOutputs(cluster) } : { exists: false };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "DeleteCluster", { cluster: inputs.name });
      if (!errorIs(r, "ClusterNotFoundException"))
        requireOk(r);
    },
  });
}
/** Own one task-definition revision; configuration changes replace, destroy deregisters (retains INACTIVE revision). */
export function ecsTaskDefinition(fqn: string, props: EcsTaskDefinitionProps) {
  return realm.resource<EcsTaskDefinitionProps, ReturnType<typeof taskOutputs>>(fqn, {
    type: "aws.ecsTaskDefinition", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "family", "containerDefinitions"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "RegisterTaskDefinition", { family: inputs.family, containerDefinitions: inputs.containerDefinitions });
      requireOk(r);
      return { outputs: taskOutputs((r.json as { taskDefinition: Task }).taskDefinition) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await jsonRequest(inputs, "ecs", "DescribeTaskDefinition", { taskDefinition: state.arn }, { awsReadOnly: true });
      if (errorIs(r, "ClientException") && !r.ok)
        throw new Error("ECS task definition lookup failed; inactive revisions remain describable");
      requireOk(r);
      const task = (r.json as { taskDefinition: Task }).taskDefinition;
      return task.status === "INACTIVE" ? { exists: false } : { exists: true, outputs: taskOutputs(task) };
    },
    async delete({ inputs, state }) {
      if (state)
        requireOk(await jsonRequest(inputs, "ecs", "DeregisterTaskDefinition", { taskDefinition: state.arn }));
    },
  });
}
/** Own service task-definition/count; destroy force-deletes; task execution/readiness is not awaited. */
export function ecsService(fqn: string, props: EcsServiceProps) {
  if (!Number.isInteger(props.desiredCount) || props.desiredCount < 0)
    throw new Error("ECS desiredCount must be a nonnegative integer");
  return realm.resource<EcsServiceProps, ReturnType<typeof serviceOutputs>>(fqn, {
    type: "aws.ecsService", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "cluster", "name"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "CreateService", { cluster: inputs.cluster, serviceName: inputs.name, taskDefinition: inputs.taskDefinition, desiredCount: inputs.desiredCount });
      requireOk(r);
      return { outputs: serviceOutputs((r.json as { service: Service }).service) };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "DescribeServices", { cluster: inputs.cluster, services: [inputs.name] }, { awsReadOnly: true });
      if (errorIs(r, "ClusterNotFoundException"))
        return { exists: false };
      requireOk(r);
      const body = r.json as { services: Service[]; failures?: Array<{ reason: string }> };
      if (body.failures?.some(failure => failure.reason !== "MISSING"))
        throw new Error("ECS service read failed");
      const service = body.services.find(value => value.serviceName === inputs.name);
      return service && service.status !== "INACTIVE" ? { exists: true, outputs: serviceOutputs(service) } : { exists: false };
    },
    async update({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "UpdateService", { cluster: inputs.cluster, service: inputs.name, taskDefinition: inputs.taskDefinition, desiredCount: inputs.desiredCount });
      requireOk(r);
      return { outputs: serviceOutputs((r.json as { service: Service }).service) };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "ecs", "DeleteService", { cluster: inputs.cluster, service: inputs.name, force: true });
      if (!errorIs(r, "ClusterNotFoundException", "ServiceNotFoundException"))
        requireOk(r);
    },
  });
}
