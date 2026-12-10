import { realm } from "vael:realm";
import { errorIs, request, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface LambdaFunctionProps extends AwsConfig {
  name: string; role: string; runtime: string; handler: string;
  /** Base64 ZIP of non-secret source code; persisted in desired inputs. */
  zipFile: string;
  description?: string;
}
interface Configuration { FunctionName: string; FunctionArn: string; Role: string; Runtime: string; Handler: string; Description?: string; CodeSha256: string }
function outputs(config: Configuration) {
  if (!config?.FunctionArn || !config.FunctionName || !config.CodeSha256)
    throw new Error("Lambda response missing function identity or code digest");
  return { name: config.FunctionName, arn: config.FunctionArn, role: config.Role, runtime: config.Runtime, handler: config.Handler, description: config.Description ?? "", codeSha256: config.CodeSha256 };
}
const path = (name: string) => `/2015-03-31/functions/${encodeURIComponent(name)}`;
/** Own ZIP function configuration, not invocation or readiness; code/runtime/role changes replace. */
export function lambdaFunction(fqn: string, props: LambdaFunctionProps) {
  return realm.resource<LambdaFunctionProps, ReturnType<typeof outputs>>(fqn, {
    type: "aws.lambdaFunction", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "role", "runtime", "handler", "zipFile"],
    async create({ inputs }) {
      const r = await request(inputs, "lambda", "/2015-03-31/functions", { method: "POST", json: { FunctionName: inputs.name, Role: inputs.role, Runtime: inputs.runtime, Handler: inputs.handler, Code: { ZipFile: inputs.zipFile }, Description: inputs.description ?? "" } });
      requireOk(r);
      return { outputs: outputs(r.json as Configuration) };
    },
    async read({ inputs }) {
      const r = await request(inputs, "lambda", path(inputs.name), { method: "GET" });
      if (errorIs(r, "ResourceNotFoundException"))
        return { exists: false };
      requireOk(r);
      return { exists: true, outputs: outputs((r.json as { Configuration: Configuration }).Configuration) };
    },
    async update({ inputs }) {
      // The same hook handles remote drift: restore all observed fields, not
      // merely the description edited locally, or a drifted role/code is adopted.
      const r = await request(inputs, "lambda", `${path(inputs.name)}/configuration`, { method: "PUT", json: { Role: inputs.role, Runtime: inputs.runtime, Handler: inputs.handler, Description: inputs.description ?? "" } });
      requireOk(r);
      const code = await request(inputs, "lambda", `${path(inputs.name)}/code`, { method: "PUT", json: { ZipFile: inputs.zipFile } });
      requireOk(code);
      return { outputs: outputs(code.json as Configuration) };
    },
    async delete({ inputs }) {
      const r = await request(inputs, "lambda", path(inputs.name), { method: "DELETE" });
      if (!errorIs(r, "ResourceNotFoundException"))
        requireOk(r);
    },
  });
}
