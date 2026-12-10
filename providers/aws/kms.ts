import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface KmsKeyProps extends AwsConfig { description?: string; deletionWindowDays?: number }
interface State { keyId: string; arn: string; description: string; keyState: string }
function outputs(json: unknown): State {
  const key = (json as { KeyMetadata: { KeyId: string; Arn: string; Description?: string; KeyState: string } }).KeyMetadata;
  if (!key?.KeyId || !key.Arn)
    throw new Error("KMS response missing key identity");
  return { keyId: key.KeyId, arn: key.Arn, description: key.Description ?? "", keyState: key.KeyState };
}
/** Symmetric KMS key; deletion schedules irreversible removal after 7–30 days. POST-only reads are blocked in plan/drift. */
export function kmsKey(fqn: string, props: KmsKeyProps) {
  const days = props.deletionWindowDays ?? 30;
  if (!Number.isInteger(days) || days < 7 || days > 30)
    throw new Error("KMS deletion window must be 7–30 days");
  return realm.resource<KmsKeyProps, State>(fqn, {
    type: "aws.kmsKey", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "kms", "CreateKey", { Description: inputs.description ?? "" }); requireOk(r); return { outputs: outputs(r.json) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await jsonRequest(inputs, "kms", "DescribeKey", { KeyId: state.keyId });
      if (errorIs(r, "NotFoundException"))
        return { exists: false }; requireOk(r);
      const key = outputs(r.json);
      return { exists: key.keyState !== "PendingDeletion", outputs: key, observedInputs: { description: key.description } };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("KMS update requires state");
      requireOk(await jsonRequest(inputs, "kms", "UpdateKeyDescription", { KeyId: state.keyId, Description: inputs.description ?? "" }));
      return { outputs: { ...state, description: inputs.description ?? "" } };
    },
    async delete({ inputs, state }) {
      if (!state || state.keyState === "PendingDeletion")
        return;
      const r = await jsonRequest(inputs, "kms", "ScheduleKeyDeletion", { KeyId: state.keyId, PendingWindowInDays: inputs.deletionWindowDays ?? 30 });
      if (!errorIs(r, "NotFoundException"))
        requireOk(r);
    },
  });
}
