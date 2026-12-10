import { guest } from "./guest.ts";
import type { GuestProps } from "./guest.ts";
/** Declare a Proxmox LXC container. */
export function lxcContainer(fqn: string, props: GuestProps) { return guest(fqn, props, "lxc"); }
