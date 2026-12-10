import { realm } from "vael:realm";
import { request, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface S3BucketProps extends AwsConfig { name: string }
interface State { name: string }
const path = (p: S3BucketProps) => `/${encodeURIComponent(p.name)}`;

/** Declare an empty S3 bucket. Delete fails while objects remain. */
export function s3Bucket(fqn: string, props: S3BucketProps) {
  return realm.resource<S3BucketProps, State>(fqn, {
    type: "aws.s3Bucket", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name"],
    async create({ inputs }) {
      const xml = inputs.region === "us-east-1" ? undefined : `<CreateBucketConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><LocationConstraint>${inputs.region}</LocationConstraint></CreateBucketConfiguration>`;
      const r = await request(inputs, "s3", path(inputs), { method: "PUT", body: xml }); requireOk(r);
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const r = await request(inputs, "s3", path(inputs), { method: "HEAD" });
      if (r.status === 404)
        return { exists: false };
      requireOk(r); return { exists: true, outputs: { name: inputs.name } };
    },
    async delete({ inputs }) {
      const r = await request(inputs, "s3", path(inputs), { method: "DELETE" });
      if (r.status !== 404)
        requireOk(r);
    },
  });
}
