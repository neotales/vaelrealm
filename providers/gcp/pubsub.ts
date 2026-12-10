import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { GcpConfig } from "./client.ts";

export interface PubsubTopicProps extends GcpConfig { name: string }
export interface PubsubSubscriptionProps extends GcpConfig { name: string; topic: string; ackDeadlineSeconds?: number }
interface TopicState { name: string }
interface SubscriptionState extends TopicState { topic: string; ackDeadlineSeconds: number }
const root = (p: GcpConfig) => `/v1/projects/${encodeURIComponent(p.project)}`;
const topicName = (p: PubsubSubscriptionProps) => p.topic.startsWith("projects/") ? p.topic : `projects/${p.project}/topics/${p.topic}`;
function named(json: unknown): TopicState {
  const name = (json as TopicState)?.name;
  if (!name)
    throw new Error("Pub/Sub response missing name");
  return { name };
}

/** Topic existence only; messages and IAM are not managed. */
export function pubsubTopic(fqn: string, props: PubsubTopicProps) {
  const path = (p: PubsubTopicProps) => `${root(p)}/topics/${encodeURIComponent(p.name)}`;
  return realm.resource<PubsubTopicProps, TopicState>(fqn, {
    type: "gcp.pubsubTopic", inputs: props, replaceOnChange: ["endpointUrl", "project", "name"],
    async create({ inputs }) { const r = await request(inputs, "pubsub", path(inputs), { method: "PUT", json: {} }); return { outputs: named(r.json) }; },
    async read({ inputs }) { const r = await request(inputs, "pubsub", path(inputs)); return r.status === 404 ? { exists: false } : { exists: true, outputs: named(r.json) }; },
    async delete({ inputs }) { await request(inputs, "pubsub", path(inputs), { method: "DELETE" }); },
  });
}

/** Pull subscription; topic may be a short ID or projects/.../topics/... name. All config changes replace. */
export function pubsubSubscription(fqn: string, props: PubsubSubscriptionProps) {
  const path = (p: PubsubSubscriptionProps) => `${root(p)}/subscriptions/${encodeURIComponent(p.name)}`;
  function outputs(json: unknown): SubscriptionState {
    const subscription = json as SubscriptionState;
    return { ...named(json), topic: subscription.topic, ackDeadlineSeconds: subscription.ackDeadlineSeconds };
  }
  return realm.resource<PubsubSubscriptionProps, SubscriptionState>(fqn, {
    type: "gcp.pubsubSubscription", inputs: props, replaceOnChange: ["endpointUrl", "project", "name", "topic", "ackDeadlineSeconds"],
    async create({ inputs }) {
      const r = await request(inputs, "pubsub", path(inputs), { method: "PUT", json: { topic: topicName(inputs), ackDeadlineSeconds: inputs.ackDeadlineSeconds ?? 10 } }); return { outputs: outputs(r.json) };
    },
    async read({ inputs }) {
      const r = await request(inputs, "pubsub", path(inputs)); if (r.status === 404)
        return { exists: false };
      const state = outputs(r.json);
      return { exists: true, outputs: state, observedInputs: { topic: state.topic === topicName(inputs) ? inputs.topic : state.topic, ...(inputs.ackDeadlineSeconds !== undefined ? { ackDeadlineSeconds: state.ackDeadlineSeconds } : {}) } };
    },
    async delete({ inputs }) { await request(inputs, "pubsub", path(inputs), { method: "DELETE" }); },
  });
}
