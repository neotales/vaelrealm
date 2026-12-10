import { declare } from "./client.ts";
import type { VaelflowProps } from "./client.ts";
/** Native pipeline configuration; never embed plaintext secrets in definitions. */
export interface PipelineProps extends VaelflowProps {}
/** Declare /api/v1/pipelines; does not trigger runs, and reads only check existence. */
export function pipeline(fqn: string, props: PipelineProps) {
  return declare(fqn, props, "pipeline", "pipelines");
}
