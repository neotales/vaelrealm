import { declare } from "./client.ts";
import type { RabbitProps } from "./client.ts";
/** Declare a RabbitMQ vhost. */
export function vhost(fqn: string, props: RabbitProps) { return declare(fqn, props, "vhost", "vhosts", false); }
