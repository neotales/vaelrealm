import { vhost } from "./vhost.ts";
import { exchange } from "./exchange.ts";
import { queue } from "./queue.ts";
import { user } from "./user.ts";
export { vhost, exchange, queue, user };
export type { RabbitProps } from "./client.ts";
export const rabbitmq = { vhost, exchange, queue, user };
