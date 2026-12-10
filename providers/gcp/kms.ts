import { locationPath, restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

export interface KmsKeyRingProps extends RestProps { location: string; retainOnDelete: true }
export interface KmsCryptoKeyProps extends KmsKeyRingProps { keyRing: string; purpose?: "ENCRYPT_DECRYPT"; labels?: Record<string, string> }
const collection = (p: KmsKeyRingProps) => `${locationPath(p)}/keyRings`;
const ringPath = (p: KmsKeyRingProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
function requireRetention(p: KmsKeyRingProps) {
  if (p.retainOnDelete !== true)
    throw new Error("KMS rings and keys cannot be deleted; retainOnDelete: true is required");
}
/** KMS has no key-ring DELETE API. Destroy forgets state but retains the ring remotely. */
export function kmsKeyRing(fqn: string, props: KmsKeyRingProps) {
  requireRetention(props);
  return restResource(fqn, "kmsKeyRing", props, {
    service: "cloudkms", path: ringPath, fields: [], replace: ["location"],
    create: (p) => ({ path: `${collection(p)}?keyRingId=${encodeURIComponent(p.name)}`, json: {} }),
    remove: async () => {},
  });
}
const keys = (p: KmsCryptoKeyProps) => `${collection(p)}/${encodeURIComponent(p.keyRing)}/cryptoKeys`;
const keyPath = (p: KmsCryptoKeyProps) => `${keys(p)}/${encodeURIComponent(p.name)}`;
/** Metadata only. Destroy retains key material; never schedules version destruction. */
export function kmsCryptoKey(fqn: string, props: KmsCryptoKeyProps) {
  requireRetention(props);
  return restResource(fqn, "kmsCryptoKey", props, {
    service: "cloudkms", path: keyPath, fields: ["purpose", "labels"], replace: ["location", "keyRing", "purpose"],
    create: (p) => ({ path: `${keys(p)}?cryptoKeyId=${encodeURIComponent(p.name)}`, json: { purpose: p.purpose ?? "ENCRYPT_DECRYPT", labels: p.labels } }),
    update: (p) => ({ path: `${keyPath(p)}?updateMask=labels`, json: { labels: p.labels ?? {} } }),
    normalize: (s) => ({ ...s, labels: s.labels ?? {} }),
    remove: async () => {},
  });
}
