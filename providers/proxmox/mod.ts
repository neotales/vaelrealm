import { qemuVm } from "./qemu.ts";
import { lxcContainer } from "./lxc.ts";
import { pool } from "./pool.ts";
export { qemuVm, lxcContainer, pool };
export { waitForUpid } from "./client.ts";
export const proxmox = { qemuVm, lxcContainer, pool };
