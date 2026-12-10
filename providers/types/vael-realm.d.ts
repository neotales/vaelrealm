declare module "vael:realm" {
  export interface SecretRef { readonly $vaelSecret: string }
  export interface EphemeralSecretRef { readonly $vaelEphemeralSecret: string }
  export interface ValueRef { readonly $vaelRef: string; readonly path: string[] }
  export type DriftPolicy = "autofix" | "error" | "observe" | "recreate" | { ignoreFields: string[] };
  export interface ResourceContext<I = Record<string, unknown>, S = Record<string, unknown>> { fqn: string; type: string; inputs: I; state: S | null; outputs: S | null; etag: string }
  export interface ReadResult<I = Record<string, unknown>, S = Record<string, unknown>> { exists: boolean; unchanged?: boolean; outputs?: S; observedInputs?: Partial<I>; etag?: string }
  export interface ResourceHandle { fqn: string; output(key: string): ValueRef }
  export const realm: {
    resource<I, S>(fqn: string, def: { type: string; inputs: I; dependsOn?: string[]; aliases?: string[]; replaceOnChange?: string[]; driftPolicy?: DriftPolicy; refreshTtlSecs?: number; create(ctx: ResourceContext<I, S>): { outputs: S; etag?: string } | Promise<{ outputs: S; etag?: string }>; read?(ctx: ResourceContext<I, S>): ReadResult<I, S> | Promise<ReadResult<I, S>>; update?(ctx: ResourceContext<I, S>): { outputs: S; etag?: string } | Promise<{ outputs: S; etag?: string }>; delete?(ctx: ResourceContext<I, S>): void | Promise<void>; batchRead?(items: Array<ResourceContext<I, S>>): Record<string, ReadResult<I, S>> | Promise<Record<string, ReadResult<I, S>>> }): ResourceHandle;
    /** Opens once per plan/apply/destroy operation, closes in reverse order on success or failure. Never persisted. Plan opens remain read-only. */
    ephemeral<S extends Record<string, unknown>>(fqn: string, def: { open(): S | Promise<S>; close?(outputs: S): void | Promise<void> }): ResourceHandle;
    secret(value: string): SecretRef; ephemeralSecret(value: string): EphemeralSecretRef;
    ref(fqn: string, ...path: string[]): ValueRef;
    /** Named exports only: realm.export({ thing: realm.ref("thing") }). Root references and the root "$stateId" name are rejected at registration. */
    export(values: Record<string, unknown>): void;
    /** Reads exports for project@stage; null if absent. Malformed scopes throw. */
    /** Read user exports by "project@stage" or immutable "id:<stateId>" (UUIDv7). */
    fromState(scope: string): Record<string, unknown> | null;
    telemetry: { span<T>(name: string, attrs: Record<string, string>, fn: () => T): T; counter(name: string, value: number, attrs?: Record<string, string>): void; histogram(name: string, value: number, attrs?: Record<string, string>): void; log(level: "debug" | "info" | "warn" | "error", message: string, attrs?: Record<string, string>): void };
  };
}
declare module "vael:realm/http" {
  import type { SecretRef } from "vael:realm";
  export interface HttpRequestOptions { method?: string; url?: string; headers?: Record<string, string | SecretRef>; json?: unknown; body?: string; ifNoneMatch?: string; timeoutMs?: number; maxRetries?: number; insecureSkipVerify?: boolean; /** Allow POST in plan only with a read-only AWS X-Amz-Target action. Never permits load-time IO. */ awsReadOnly?: boolean; auth?: { type: "bearer"; token: string | SecretRef } | { type: "pveApiToken"; tokenId: string; secret: string | SecretRef } | { type: "basic"; username: string; password: string | SecretRef } }
  export interface HttpResponse { status: number; ok: boolean; notModified: boolean; headers: Record<string, string>; etag?: string; text: string; json: unknown }
  export const http: { request(opts: HttpRequestOptions): Promise<HttpResponse>; get(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>; post(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>; put(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>; patch(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>; del(url: string, opts?: HttpRequestOptions): Promise<HttpResponse> };
}
declare module "vael:realm/docker" {
  import type { SecretRef } from "vael:realm";
  export const docker: {
    listContainers(opts?: { host?: string; all?: boolean }): Promise<Array<Record<string, unknown>>>;
    /** Raw Config.Env is always null, including across engine restarts. */
    inspectContainer(idOrName: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>;
    createContainer(spec: { host?: string; name: string; image: string; cmd?: string[]; entrypoint?: string[]; workingDir?: string; user?: string; hostname?: string; restartPolicy?: "no" | "always" | "unless-stopped" | "on-failure"; env?: Record<string, string | SecretRef>; labels?: Record<string, string>; ports?: Record<string, number | string>; network?: string; mounts?: Array<{ source: string; target: string; readOnly?: boolean }> }): Promise<{ id: string }>;
    startContainer(idOrName: string, opts?: { host?: string }): Promise<void>; stopContainer(idOrName: string, opts?: { host?: string; timeoutSecs?: number }): Promise<void>; removeContainer(idOrName: string, opts?: { host?: string; force?: boolean }): Promise<void>;
    listNetworks(opts?: { host?: string }): Promise<Array<Record<string, unknown>>>; inspectNetwork(idOrName: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>; createNetwork(spec: { host?: string; name: string; driver?: string; internal?: boolean; labels?: Record<string, string>; options?: Record<string, string> }): Promise<{ id: string }>; removeNetwork(idOrName: string, opts?: { host?: string }): Promise<void>;
    listVolumes(opts?: { host?: string }): Promise<Array<Record<string, unknown>>>; inspectVolume(name: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>; createVolume(spec: { host?: string; name: string; driver?: string; labels?: Record<string, string>; driverOpts?: Record<string, string> }): Promise<{ name: string }>; removeVolume(name: string, opts?: { host?: string; force?: boolean }): Promise<void>;
    pullImage(image: string, opts?: { host?: string; tag?: string; platform?: string }): Promise<{ pulled: boolean; events: unknown[] }>;
    inspectImage(image: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>;
    removeImage(image: string, opts?: { host?: string; force?: boolean; noPrune?: boolean }): Promise<void>;
  };
}
declare module "vael:realm/sql" {
  import type { SecretRef } from "vael:realm";
  export interface PgConnOpts { host: string; port?: number; user: string; password: string | SecretRef; database: string; allowLoopbackPlaintext?: boolean }
  export interface MssqlConnOpts { host: string; port?: number; user: string; password: string | SecretRef; database: string; allowLoopbackPlaintext?: boolean; insecureSkipVerify?: boolean }
  export const sql: { pgExec(conn: PgConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rowsAffected: number }>; pgQuery(conn: PgConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rows: Array<Record<string, unknown>> }>; pgSetRolePassword(conn: PgConnOpts, roleName: string, password: string | SecretRef): Promise<{ rowsAffected: number }>;
    mssqlExec(conn: MssqlConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rowsAffected: number }>;
    /** Conservative read-only SELECT grammar; no functions, joins, CTEs, batches or SELECT INTO. */
    mssqlQuery(conn: MssqlConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rows: Array<Record<string, unknown>> }>;
    /** Creates/changes a SQL-auth login password, rendering DDL only in Rust. */
    mssqlLogin(conn: MssqlConnOpts, name: string, password: SecretRef, create: boolean): Promise<{ rowsAffected: number }>;
  };
}
declare module "vael:realm/runner" {
  import type { SecretRef } from "vael:realm";
  export interface RunResult { exitCode: number; stdout: string; stderr: string }
  export interface LocalRunOptions { cmd: string; args?: string[]; cwd?: string; env?: Record<string, string | SecretRef>; timeoutMs?: number; readOnly?: boolean }
  export interface SshRunOptions {
    host: string; port?: number; username: string;
    auth: { type: "key"; privateKey: SecretRef; passphrase?: SecretRef } | { type: "password"; password: SecretRef };
    /** OpenSSH known_hosts document text, not a file path. */
    knownHosts?: string; insecureAcceptHostKey?: boolean;
    cmd: string; env?: Record<string, string | SecretRef>; timeoutMs?: number; readOnly?: boolean;
  }
  export const runner: {
    /** Never allowed during load. Plan requires readOnly:true. Default deadline 60s; 4 MiB per output stream. */
    local(opts: LocalRunOptions): Promise<RunResult>;
    /** Same phase/deadline/output rules as local; credentials require secret handles. */
    ssh(opts: SshRunOptions): Promise<RunResult>;
  };
}
declare module "vael:realm/vault" {
  import type { SecretRef, EphemeralSecretRef } from "vael:realm";
  export const vault: {
    /** Synchronous. Requires an embedder-configured vault driver; unavailable in the stock CLI. */
    getUri(uri: string): SecretRef;
    fromEnv(varName: string): SecretRef;
    awsFromEnv(): { accessKeyId: string; secretAccessKey: SecretRef; sessionToken: EphemeralSecretRef | null };
    azureFromEnv(): { tenantId: string; clientId: string; clientSecret: SecretRef };
  };
}
