import { guest } from "./guest.ts";
import type { GuestProps } from "./guest.ts";
/** Declare a Proxmox QEMU virtual machine. */
export function qemuVm(fqn: string, props: GuestProps) { return guest(fqn, props, "qemu"); }
