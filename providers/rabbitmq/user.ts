import { declare } from "./client.ts";
import type { RabbitProps } from "./client.ts";
/** Declare a RabbitMQ user. */
export function user(fqn: string, props: RabbitProps) { return declare(fqn, props, "user", "users", false); }
