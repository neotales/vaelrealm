import { realm } from "vael:realm";
import { docker } from "vael:realm/docker";

export interface ImageProps {
  host?: string;
  image: string;
  platform?: string;
  dependsOn?: string[];
}

function outputs(found: Record<string, unknown>) {
  // Docker reports sets; ordering changes alone must not cause output drift.
  const repoTags = [...((found.repo_tags ?? []) as string[])].sort();
  const repoDigests = [...((found.repo_digests ?? []) as string[])].sort();
  return { id: String(found.id), digest: repoDigests[0] ?? String(found.id), repoTags, repoDigests };
}

/** Own a local image reference. Destroy untags it without forcing shared-image removal. */
export function image(fqn: string, props: ImageProps) {
  return realm.resource<ImageProps, ReturnType<typeof outputs>>(fqn, {
    type: "docker.image",
    inputs: props,
    dependsOn: props.dependsOn,
    replaceOnChange: ["host", "image", "platform"],
    async create({ inputs }) {
      await docker.pullImage(inputs.image, { host: inputs.host, platform: inputs.platform });
      const found = await docker.inspectImage(inputs.image, { host: inputs.host });
      if (!found)
        throw new Error("Pulled Docker image is missing");
      return { outputs: outputs(found) };
    },
    async read({ inputs }) {
      const found = await docker.inspectImage(inputs.image, { host: inputs.host });
      return found ? { exists: true, outputs: outputs(found) } : { exists: false };
    },
    async delete({ inputs }) {
      if (await docker.inspectImage(inputs.image, { host: inputs.host }))
        await docker.removeImage(inputs.image, { host: inputs.host, noPrune: true });
    },
  });
}
