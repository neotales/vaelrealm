import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { CloudflareAuth } from "./client.ts";

export interface WorkerScriptProps extends CloudflareAuth { accountId: string; scriptName: string; script: string }
interface State { scriptName: string }
const path = (p: WorkerScriptProps) => `/accounts/${encodeURIComponent(p.accountId)}/workers/scripts/${encodeURIComponent(p.scriptName)}`;
async function put(p: WorkerScriptProps) {
  await request(p, path(p), { method: "PUT", headers: { "content-type": "application/javascript" }, body: p.script });
  return { outputs: { scriptName: p.scriptName } };
}

/** Legacy service-worker syntax only (addEventListener); not ES modules. Script contents must not contain secrets. */
export function workerScript(fqn: string, props: WorkerScriptProps) {
  return realm.resource<WorkerScriptProps, State>(fqn, {
    type: "cloudflare.workerScript", inputs: props, replaceOnChange: ["baseUrl", "accountId", "scriptName"],
    create: ({ inputs }) => put(inputs),
    async read({ inputs }) {
      const r = await request(inputs, path(inputs));
      if (r.status === 404)
        return { exists: false };
      // This endpoint returns source text, not the normal Cloudflare result envelope.
      const contentType = r.headers["content-type"] ?? "";
      if (contentType.includes("multipart/"))
        throw new Error("Module Worker encountered; this provider supports legacy script syntax only");
      return { exists: true, outputs: { scriptName: inputs.scriptName }, observedInputs: { script: r.text } };
    },
    update: ({ inputs }) => put(inputs),
    async delete({ inputs }) { await request(inputs, path(inputs), { method: "DELETE" }); },
  });
}
