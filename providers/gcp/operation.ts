import { request } from "./client.ts";
import type { GcpConfig, Service } from "./client.ts";
import type { State } from "./resource.ts";

/** Await a bounded Google LRO; never return operation metadata as resource state. */
export async function completed(config: GcpConfig, service: Service, version: string, value: State): Promise<void> {
  let operation = value;
  for (let attempt = 0; attempt < 60; attempt++) {
    if (operation.error)
      throw new Error("GCP operation failed");
    if (operation.done === true || operation.status === "DONE")
      return;
    if (typeof operation.name !== "string" || !/^(?:projects\/[a-zA-Z0-9._-]+\/locations\/[a-zA-Z0-9._-]+\/)?operations\/[a-zA-Z0-9._-]+$/.test(operation.name))
      throw new Error("GCP operation missing valid identity");
    const response = await request(config, service, `/${version}/${operation.name}`);
    if (!response.ok)
      throw new Error("GCP operation not found");
    operation = response.json as State;
  }
  throw new Error("GCP operation still pending after 60 reads; inspect before retrying");
}
