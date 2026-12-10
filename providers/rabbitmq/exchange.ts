import { declare } from "./client.ts";
import type { RabbitProps } from "./client.ts";
/** Declare a RabbitMQ exchange. */
export function exchange(fqn: string, props: RabbitProps) { return declare(fqn, props, "exchange", "exchanges", true); }
