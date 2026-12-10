import { declare } from "./client.ts";
import type { RabbitProps } from "./client.ts";
/** Declare a RabbitMQ queue. */
export function queue(fqn: string, props: RabbitProps) { return declare(fqn, props, "queue", "queues", true); }
