import { projectPath, restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

export interface PubsubTopicProps extends RestProps { labels?: Record<string, string> }
export interface PubsubSubscriptionProps extends RestProps { topic: string; ackDeadlineSeconds?: number; labels?: Record<string, string> }
const topics = (p: PubsubTopicProps) => `${projectPath(p)}/topics/${encodeURIComponent(p.name)}`;
const subscriptions = (p: PubsubSubscriptionProps) => `${projectPath(p)}/subscriptions/${encodeURIComponent(p.name)}`;
const topicName = (p: PubsubSubscriptionProps) => p.topic.startsWith("projects/") ? p.topic : `projects/${p.project}/topics/${p.topic}`;

/** Manage topic existence and optional labels, not messages or IAM. */
export function pubsubTopic(fqn: string, props: PubsubTopicProps) {
  return restResource(fqn, "pubsubTopic", props, {
    service: "pubsub", path: topics, fields: ["labels"],
    create: (p) => ({ path: topics(p), method: "PUT", json: { labels: p.labels } }),
    update: (p) => ({ path: `${topics(p)}?updateMask=labels`, json: { topic: { name: topics(p).slice(4), labels: p.labels ?? {} } } }),
    normalize: (s) => ({ ...s, labels: s.labels ?? {} }),
  });
}

/** Pull subscription. Topic changes replace and lose backlog; ack deadline and labels update. */
export function pubsubSubscription(fqn: string, props: PubsubSubscriptionProps) {
  // Canonicalize short topic IDs once so observed and desired names compare equally.
  const inputs = { ...props, topic: topicName(props) };
  return restResource(fqn, "pubsubSubscription", inputs, {
    service: "pubsub", path: subscriptions, fields: ["topic", "ackDeadlineSeconds", "labels"], replace: ["topic"],
    create: (p) => ({ path: subscriptions(p), method: "PUT", json: { topic: p.topic, ackDeadlineSeconds: p.ackDeadlineSeconds ?? 10, labels: p.labels } }),
    update: (p) => ({
      path: `${subscriptions(p)}?updateMask=${["ackDeadlineSeconds", "labels"].filter((key) => p[key as keyof PubsubSubscriptionProps] !== undefined).join(",")}`,
      json: { subscription: { name: subscriptions(p).slice(4), ackDeadlineSeconds: p.ackDeadlineSeconds, labels: p.labels } },
    }),
    normalize: (s) => ({ ...s, labels: s.labels ?? {} }),
  });
}
