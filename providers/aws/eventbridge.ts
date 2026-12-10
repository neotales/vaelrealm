import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface EventBusProps extends AwsConfig { name: string }
interface BusState { name: string; arn: string }
export interface EventRuleProps extends AwsConfig {
  name: string;
  /** Bus name or a bus resource's name output; defaults to the default event bus. */
  eventBusName?: string;
  eventPattern?: Record<string, unknown>;
  scheduleExpression?: string;
  description?: string;
  state?: "ENABLED" | "DISABLED";
}
interface RuleState {
  name: string; arn: string; eventPattern: Record<string, unknown> | null;
  scheduleExpression: string; description: string; state: string;
}
const missing = (r: Parameters<typeof errorIs>[0]) => errorIs(r, "ResourceNotFoundException");
function identity(name: string, arn: unknown): BusState {
  if (typeof arn !== "string" || !arn)
    throw new Error("EventBridge response missing ARN");
  return { name, arn };
}

/** Custom event bus existence. Rename replaces; rules must be deleted before the bus. */
export function eventBus(fqn: string, props: EventBusProps) {
  return realm.resource<EventBusProps, BusState>(fqn, {
    type: "aws.eventBus", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "events", "CreateEventBus", { Name: inputs.name });
      requireOk(r);
      return { outputs: identity(inputs.name, (r.json as { EventBusArn: string }).EventBusArn) };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "events", "DescribeEventBus", { Name: inputs.name }, { awsReadOnly: true });
      if (missing(r))
        return { exists: false };
      requireOk(r);
      return { exists: true, outputs: identity(inputs.name, (r.json as { Arn: string }).Arn) };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "events", "DeleteEventBus", { Name: inputs.name });
      if (!missing(r))
        requireOk(r);
    },
  });
}

async function put(p: EventRuleProps) {
  const r = await jsonRequest(p, "events", "PutRule", {
    Name: p.name, EventBusName: p.eventBusName ?? "default",
    EventPattern: p.eventPattern === undefined ? undefined : JSON.stringify(p.eventPattern),
    ScheduleExpression: p.scheduleExpression, Description: p.description ?? "", State: p.state ?? "ENABLED",
  });
  requireOk(r);
  return { outputs: {
    ...identity(p.name, (r.json as { RuleArn: string }).RuleArn),
    eventPattern: p.eventPattern ?? null, scheduleExpression: p.scheduleExpression ?? "",
    description: p.description ?? "", state: p.state ?? "ENABLED",
  } };
}

/** EventBridge rule metadata only, without targets. Updates replace the complete pattern/schedule. */
export function eventRule(fqn: string, props: EventRuleProps) {
  if (!props.eventPattern && !props.scheduleExpression)
    throw new Error("EventBridge rule requires an event pattern or schedule");
  return realm.resource<EventRuleProps, RuleState>(fqn, {
    type: "aws.eventRule", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "eventBusName"],
    create: ({ inputs }) => put(inputs),
    update: ({ inputs }) => put(inputs),
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "events", "DescribeRule", { Name: inputs.name, EventBusName: inputs.eventBusName ?? "default" }, { awsReadOnly: true });
      if (missing(r))
        return { exists: false };
      requireOk(r);
      const rule = r.json as { Arn: string; EventPattern?: string; ScheduleExpression?: string; Description?: string; State: string };
      return { exists: true, outputs: {
        ...identity(inputs.name, rule.Arn), eventPattern: rule.EventPattern ? JSON.parse(rule.EventPattern) : null,
        scheduleExpression: rule.ScheduleExpression ?? "", description: rule.Description ?? "", state: rule.State,
      } };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "events", "DeleteRule", { Name: inputs.name, EventBusName: inputs.eventBusName ?? "default" });
      if (!missing(r))
        requireOk(r);
    },
  });
}
