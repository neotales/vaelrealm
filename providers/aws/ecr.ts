import { realm } from "vael:realm";
import { errorIs, jsonRequest, requireOk } from "./client.ts";
import type { AwsConfig } from "./client.ts";

export interface EcrRepositoryProps extends AwsConfig {
  name: string;
  /** Changing mutability replaces the repository; deletion refuses nonempty repositories. */
  imageTagMutability?: "MUTABLE" | "IMMUTABLE";
}
interface State { name: string; arn: string; repositoryUri: string; imageTagMutability: string }
interface Repository { repositoryName: string; repositoryArn: string; repositoryUri: string; imageTagMutability: string }
function outputs(repository: Repository): State {
  if (!repository?.repositoryArn || !repository.repositoryUri)
    throw new Error("ECR response missing repository identity");
  return { name: repository.repositoryName, arn: repository.repositoryArn, repositoryUri: repository.repositoryUri, imageTagMutability: repository.imageTagMutability };
}

/** Empty ECR repository. Name or tag mutability changes replace; images are never force-deleted. */
export function ecrRepository(fqn: string, props: EcrRepositoryProps) {
  return realm.resource<EcrRepositoryProps, State>(fqn, {
    type: "aws.ecrRepository", inputs: props, replaceOnChange: ["endpointUrl", "region", "accountId", "name", "imageTagMutability"],
    async create({ inputs }) {
      const r = await jsonRequest(inputs, "ecr", "CreateRepository", { repositoryName: inputs.name, imageTagMutability: inputs.imageTagMutability ?? "MUTABLE" });
      requireOk(r);
      return { outputs: outputs((r.json as { repository: Repository }).repository) };
    },
    async read({ inputs }) {
      const r = await jsonRequest(inputs, "ecr", "DescribeRepositories", { repositoryNames: [inputs.name] }, { awsReadOnly: true });
      if (errorIs(r, "RepositoryNotFoundException"))
        return { exists: false };
      requireOk(r);
      const repository = (r.json as { repositories: Repository[] }).repositories.find((item) => item.repositoryName === inputs.name);
      return repository ? { exists: true, outputs: outputs(repository) } : { exists: false };
    },
    async delete({ inputs }) {
      const r = await jsonRequest(inputs, "ecr", "DeleteRepository", { repositoryName: inputs.name, force: false });
      if (!errorIs(r, "RepositoryNotFoundException"))
        requireOk(r);
    },
  });
}
