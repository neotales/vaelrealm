declare module "vael:realm" {
  /** Opaque secret handle; plaintext is resolved by host capabilities, not by provider code. */
  export interface SecretRef { readonly $vaelSecret: string }
  /** Operation-scoped secret handle; must not be persisted in resource state. */
  export interface EphemeralSecretRef { readonly $vaelEphemeralSecret: string }
  /** Deferred resource output reference, resolved by the engine during execution. */
  export interface ValueRef { readonly $vaelRef: string; readonly path: string[] }
  /** Reconciliation behavior for remote changes; ignoreFields excludes selected fields. */
  export type DriftPolicy = "autofix" | "error" | "observe" | "recreate" | { ignoreFields: string[] };
  /** Lifecycle callback context; state/outputs are null before a resource has state. */
  export interface ResourceContext<I = Record<string, unknown>, S = Record<string, unknown>> { fqn: string; type: string; inputs: I; state: S | null; outputs: S | null; etag: string }
  /** Observation result; report missing resources with exists:false, not an empty output object. */
  export interface ReadResult<I = Record<string, unknown>, S = Record<string, unknown>> { exists: boolean; unchanged?: boolean; outputs?: S; observedInputs?: Partial<I>; etag?: string }
  /** Registration handle, not a live remote resource or an eagerly resolved output. */
  export interface ResourceHandle {
    fqn: string;
    /**
     * References one output without reading the remote resource during load.
     * @param key Top-level output field.
     * @returns A deferred reference usable in another resource's inputs.
     * @example const id = resource.output("id");
     */
    output(key: string): ValueRef;
  }
  /** Resource registration, deferred values, secrets and operation telemetry. */
  export const realm: {
    /**
     * Registers desired state; callbacks perform IO only in their allowed execution phases.
     * Inputs and outputs are persisted: wrap sensitive inputs in secret handles.
     * @param fqn Unique resource identity within the loaded realm.
     * @param def Desired inputs, dependency/replacement rules and lifecycle callbacks.
     * @returns A handle for wiring deferred outputs; registration does not create remotely.
     * @example
     * import { realm } from "vael:realm";
     * const marker = realm.resource("demo.marker", {
     *   type: "example.marker", inputs: { name: "demo" },
     *   create: ({ inputs }) => ({ outputs: { name: inputs.name } }),
     * });
     */
    resource<I, S>(fqn: string, def: { type: string; inputs: I; dependsOn?: string[]; aliases?: string[]; replaceOnChange?: string[]; driftPolicy?: DriftPolicy; refreshTtlSecs?: number; create(ctx: ResourceContext<I, S>): { outputs: S; etag?: string } | Promise<{ outputs: S; etag?: string }>; read?(ctx: ResourceContext<I, S>): ReadResult<I, S> | Promise<ReadResult<I, S>>; update?(ctx: ResourceContext<I, S>): { outputs: S; etag?: string } | Promise<{ outputs: S; etag?: string }>; delete?(ctx: ResourceContext<I, S>): void | Promise<void>; batchRead?(items: Array<ResourceContext<I, S>>): Record<string, ReadResult<I, S>> | Promise<Record<string, ReadResult<I, S>>> }): ResourceHandle;
    /**
     * Opens once per plan/apply/destroy; closes in reverse order on success or failure.
     * Outputs are never persisted. Plan opens remain read-only.
     * @param fqn Unique ephemeral identity.
     * @param def Acquire callback and optional cleanup callback owned by the engine.
     * @returns A handle whose outputs are available only during the operation.
     * @example const session = realm.ephemeral("demo.session", { open: () => ({ mode: "demo" }) });
     */
    ephemeral<S extends Record<string, unknown>>(fqn: string, def: { open(): S | Promise<S>; close?(outputs: S): void | Promise<void> }): ResourceHandle;
    /**
     * Registers plaintext as a host-managed secret for sealed persistence.
     * Prefer vault.fromEnv over embedding sensitive literals in source.
     * @param value Sensitive value; never log it.
     * @returns An opaque handle, not an encrypted string for application use.
     * @example const password = realm.secret("synthetic-example-only");
     */
    secret(value: string): SecretRef;
    /**
     * Registers a transient value that must not enter persisted state.
     * @param value Operation-scoped plaintext.
     * @returns An ephemeral secret handle.
     * @example const token = realm.ephemeralSecret("synthetic-session-only");
     */
    ephemeralSecret(value: string): EphemeralSecretRef;
    /**
     * References a registered resource's outputs without evaluating them during load.
     * @param fqn Resource identity.
     * @param path Output path segments; omit to reference the output root.
     * @returns A deferred reference, not the current remote value.
     * @example const address = realm.ref("demo.server", "address");
     */
    ref(fqn: string, ...path: string[]): ValueRef;
    /**
     * Publishes named user exports; root references and the root "$stateId" name are rejected.
     * @param values Named values or references to output fields.
     * @returns Nothing; registers the export map.
     * @example realm.export({ address: realm.ref("demo.server", "address") });
     */
    export(values: Record<string, unknown>): void;
    /**
     * Reads another state's user exports; malformed scopes throw.
     * @param scope "project@stage" or immutable "id:<stateId>" with a UUIDv7 state ID.
     * @returns The export map, or null when absent.
     * @example const shared = realm.fromState("network@dev");
     */
    fromState(scope: string): Record<string, unknown> | null;
    /** Structured operation instrumentation; never include credentials or sensitive input values. */
    telemetry: {
      /**
       * Runs a callback inside a named telemetry span.
       * @param name Stable operation name.
       * @param attrs Non-sensitive string attributes.
       * @param fn Instrumented work.
       * @returns The callback's result.
       * @example const count = realm.telemetry.span("count", {}, () => 1);
       */
      span<T>(name: string, attrs: Record<string, string>, fn: () => T): T;
      /**
       * Records a counter measurement.
       * @param name Metric name.
       * @param value Measurement amount.
       * @param attrs Optional non-sensitive dimensions.
       * @returns Nothing.
       * @example realm.telemetry.counter("resources.checked", 1);
       */
      counter(name: string, value: number, attrs?: Record<string, string>): void;
      /**
       * Records a histogram sample; use a consistent unit per metric.
       * @param name Metric name.
       * @param value Sample value.
       * @param attrs Optional non-sensitive dimensions.
       * @returns Nothing.
       * @example realm.telemetry.histogram("batch.size", 4);
       */
      histogram(name: string, value: number, attrs?: Record<string, string>): void;
      /**
       * Emits structured diagnostic text without sensitive payloads.
       * @param level Severity.
       * @param message Safe diagnostic message.
       * @param attrs Optional non-sensitive attributes.
       * @returns Nothing.
       * @example realm.telemetry.log("info", "Reconciliation complete");
       */
      log(level: "debug" | "info" | "warn" | "error", message: string, attrs?: Record<string, string>): void;
    };
  };
}
declare module "vael:realm/http" {
  import type { SecretRef } from "vael:realm";
  /** Host HTTP options; timeoutMs is milliseconds. Use secret handles in headers/auth. */
  export interface HttpRequestOptions { method?: string; url?: string; headers?: Record<string, string | SecretRef>; json?: unknown; body?: string; ifNoneMatch?: string; timeoutMs?: number; maxRetries?: number; insecureSkipVerify?: boolean; /** Allow POST in plan only with a read-only AWS X-Amz-Target action. Never permits load-time IO. */ awsReadOnly?: boolean; auth?: { type: "bearer"; token: string | SecretRef } | { type: "pveApiToken"; tokenId: string; secret: string | SecretRef } | { type: "basic"; username: string; password: string | SecretRef } }
  /** Buffered response; inspect status/ok before interpreting json as a service-specific shape. */
  export interface HttpResponse { status: number; ok: boolean; notModified: boolean; headers: Record<string, string>; etag?: string; text: string; json: unknown }
  /** Phase-guarded HTTP: load denies IO; plan/drift deny mutations except validated AWS reads. */
  export const http: {
    /**
     * Sends a request through the host's policy and secret-resolution boundary.
     * @param opts URL, method, body and transport settings; redirects are not followed.
     * @returns A buffered response; transport/policy failures reject.
     * @example
     * import { http } from "vael:realm/http";
     * // Inside a lifecycle callback, not during module load:
     * const response = await http.request({ url: "http://127.0.0.1:4566/", method: "GET" });
     */
    request(opts: HttpRequestOptions): Promise<HttpResponse>;
    /**
     * Reads an HTTP endpoint.
     * @param url Absolute request URL.
     * @param opts Headers, authentication and transport options.
     * @returns The buffered GET response.
     * @example const response = await http.get("http://127.0.0.1:4566/");
     */
    get(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>;
    /**
     * Sends a POST; plan permits only independently validated read-only AWS targets.
     * @param url Absolute request URL.
     * @param opts Body, headers, authentication and transport options.
     * @returns The buffered POST response.
     * @example const response = await http.post("http://127.0.0.1:8080/items", { json: { name: "demo" } });
     */
    post(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>;
    /**
     * Sends a PUT during a mutating lifecycle phase.
     * @param url Absolute request URL.
     * @param opts Body, headers, authentication and transport options.
     * @returns The buffered PUT response.
     * @example const response = await http.put("http://127.0.0.1:8080/items/demo", { json: { enabled: true } });
     */
    put(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>;
    /**
     * Sends a PATCH during a mutating lifecycle phase.
     * @param url Absolute request URL.
     * @param opts Body, headers, authentication and transport options.
     * @returns The buffered PATCH response.
     * @example const response = await http.patch("http://127.0.0.1:8080/items/demo", { json: { enabled: false } });
     */
    patch(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>;
    /**
     * Sends a DELETE during a mutating lifecycle phase.
     * @param url Absolute request URL.
     * @param opts Headers, authentication and transport options.
     * @returns The buffered DELETE response; inspect status for service-specific absence.
     * @example const response = await http.del("http://127.0.0.1:8080/items/demo");
     */
    del(url: string, opts?: HttpRequestOptions): Promise<HttpResponse>;
  };
}
declare module "vael:realm/docker" {
  import type { SecretRef } from "vael:realm";
  /** Host Docker operations; load denies IO, plan/drift allow inspection but not mutation. */
  export const docker: {
    /**
     * Lists containers on the selected daemon.
     * @param opts Optional daemon host and all:true to include stopped containers.
     * @returns Container summary snapshots.
     * @example
     * import { docker } from "vael:realm/docker";
     * // Call inside a lifecycle callback:
     * const containers = await docker.listContainers({ all: true });
     */
    listContainers(opts?: { host?: string; all?: boolean }): Promise<Array<Record<string, unknown>>>;
    /**
     * Inspects a container; raw Config.Env is always null, including across engine restarts.
     * @param idOrName Container identity.
     * @param opts Optional daemon host.
     * @returns A sanitized snapshot, or null if absent.
     * @example const container = await docker.inspectContainer("demo");
     */
    inspectContainer(idOrName: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>;
    /**
     * Creates a stopped container; the caller owns starting and removing it.
     * @param spec Image/configuration; wrap sensitive environment entries in secret handles.
     * @returns The created container ID.
     * @example const created = await docker.createContainer({ name: "demo", image: "alpine:3.21" });
     */
    createContainer(spec: { host?: string; name: string; image: string; cmd?: string[]; entrypoint?: string[]; workingDir?: string; user?: string; hostname?: string; restartPolicy?: "no" | "always" | "unless-stopped" | "on-failure"; env?: Record<string, string | SecretRef>; labels?: Record<string, string>; ports?: Record<string, number | string>; network?: string; mounts?: Array<{ source: string; target: string; readOnly?: boolean }> }): Promise<{ id: string }>;
    /**
     * Starts a container; does not wait for application readiness.
     * @param idOrName Container identity.
     * @param opts Optional daemon host.
     * @returns Completion of the daemon request.
     * @example await docker.startContainer("demo");
     */
    startContainer(idOrName: string, opts?: { host?: string }): Promise<void>;
    /**
     * Stops a container without removing it.
     * @param idOrName Container identity.
     * @param opts Optional daemon host and shutdown timeout in seconds.
     * @returns Completion of the daemon request.
     * @example await docker.stopContainer("demo", { timeoutSecs: 10 });
     */
    stopContainer(idOrName: string, opts?: { host?: string; timeoutSecs?: number }): Promise<void>;
    /**
     * Removes a container and its writable layer.
     * @param idOrName Container identity.
     * @param opts Optional daemon host; force permits removal while running.
     * @returns Completion of the daemon request.
     * @example await docker.removeContainer("demo");
     */
    removeContainer(idOrName: string, opts?: { host?: string; force?: boolean }): Promise<void>;
    /**
     * Lists daemon networks.
     * @param opts Optional daemon host.
     * @returns Network summary snapshots.
     * @example const networks = await docker.listNetworks();
     */
    listNetworks(opts?: { host?: string }): Promise<Array<Record<string, unknown>>>;
    /**
     * Inspects a network.
     * @param idOrName Network identity.
     * @param opts Optional daemon host.
     * @returns A snapshot, or null if absent.
     * @example const network = await docker.inspectNetwork("demo");
     */
    inspectNetwork(idOrName: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>;
    /**
     * Creates a network owned by the caller.
     * @param spec Network name, driver and isolation settings.
     * @returns The created network ID.
     * @example const network = await docker.createNetwork({ name: "demo", internal: true });
     */
    createNetwork(spec: { host?: string; name: string; driver?: string; internal?: boolean; labels?: Record<string, string>; options?: Record<string, string> }): Promise<{ id: string }>;
    /**
     * Removes an unused network; attached endpoints may prevent deletion.
     * @param idOrName Network identity.
     * @param opts Optional daemon host.
     * @returns Completion of the daemon request.
     * @example await docker.removeNetwork("demo");
     */
    removeNetwork(idOrName: string, opts?: { host?: string }): Promise<void>;
    /**
     * Lists daemon volumes.
     * @param opts Optional daemon host.
     * @returns Volume summary snapshots.
     * @example const volumes = await docker.listVolumes();
     */
    listVolumes(opts?: { host?: string }): Promise<Array<Record<string, unknown>>>;
    /**
     * Inspects a named volume.
     * @param name Volume name.
     * @param opts Optional daemon host.
     * @returns A snapshot, or null if absent.
     * @example const volume = await docker.inspectVolume("demo-data");
     */
    inspectVolume(name: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>;
    /**
     * Creates a named volume; the caller owns its eventual removal.
     * @param spec Volume name, driver and options.
     * @returns The volume name.
     * @example const volume = await docker.createVolume({ name: "demo-data" });
     */
    createVolume(spec: { host?: string; name: string; driver?: string; labels?: Record<string, string>; driverOpts?: Record<string, string> }): Promise<{ name: string }>;
    /**
     * Removes a named volume, destroying its data.
     * @param name Volume name.
     * @param opts Optional daemon host and force flag.
     * @returns Completion of the daemon request.
     * @example await docker.removeVolume("demo-data");
     */
    removeVolume(name: string, opts?: { host?: string; force?: boolean }): Promise<void>;
    /**
     * Pulls an image reference onto the selected daemon.
     * @param image Registry image reference.
     * @param opts Optional daemon host, tag and target platform.
     * @returns Pull completion and daemon progress events.
     * @example const result = await docker.pullImage("alpine:3.21");
     */
    pullImage(image: string, opts?: { host?: string; tag?: string; platform?: string }): Promise<{ pulled: boolean; events: unknown[] }>;
    /**
     * Inspects an image already present on the daemon.
     * @param image Image reference or ID.
     * @param opts Optional daemon host.
     * @returns A snapshot, or null if absent.
     * @example const image = await docker.inspectImage("alpine:3.21");
     */
    inspectImage(image: string, opts?: { host?: string }): Promise<Record<string, unknown> | null>;
    /**
     * Removes an image reference; containers or other tags may prevent removal.
     * @param image Image reference or ID.
     * @param opts Optional daemon host, force and parent-pruning controls.
     * @returns Completion of the daemon request.
     * @example await docker.removeImage("alpine:3.21", { noPrune: true });
     */
    removeImage(image: string, opts?: { host?: string; force?: boolean; noPrune?: boolean }): Promise<void>;
  };
}
declare module "vael:realm/sql" {
  import type { SecretRef } from "vael:realm";
  /** PostgreSQL connection settings; prefer secret handles and verified TLS. Plaintext is loopback-only. */
  export interface PgConnOpts { host: string; port?: number; user: string; password: string | SecretRef; database: string; allowLoopbackPlaintext?: boolean }
  /** SQL Server connection; TLS verification is default. Plaintext and insecure TLS options are exclusive. */
  export interface MssqlConnOpts { host: string; port?: number; user: string; password: string | SecretRef; database: string; allowLoopbackPlaintext?: boolean; insecureSkipVerify?: boolean }
  /** Host-managed SQL connections and secret binding; no SQL calls are allowed during load. */
  export const sql: {
    /**
     * Executes PostgreSQL SQL during apply/destroy; avoid interpolating values.
     * @param conn Connection settings.
     * @param query SQL with PostgreSQL positional placeholders ($1, $2, ...).
     * @param params Bound values in placeholder order.
     * @returns Affected row count.
     * @example
     * import { sql } from "vael:realm/sql";
     * import { vault } from "vael:realm/vault";
     * const conn = { host: "localhost", user: "admin", database: "app", password: vault.fromEnv("PG_PASSWORD") };
     * // Inside a mutating lifecycle callback:
     * await sql.pgExec(conn, "UPDATE settings SET enabled = $1", [true]);
     */
    pgExec(conn: PgConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rowsAffected: number }>;
    /**
     * Queries PostgreSQL through the host's read-only observation boundary.
     * @param conn Connection settings.
     * @param query Read-only SQL with positional placeholders.
     * @param params Bound values in placeholder order.
     * @returns Buffered row objects.
     * @example const result = await sql.pgQuery(conn, "SELECT datname FROM pg_database WHERE datname = $1", ["app"]);
     */
    pgQuery(conn: PgConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rows: Array<Record<string, unknown>> }>;
    /**
     * Changes a role password with literal rendering confined to Rust.
     * @param conn Administrative connection.
     * @param roleName Existing role identifier, not SQL.
     * @param password New password; prefer a secret handle.
     * @returns Affected row count, not the password.
     * @example await sql.pgSetRolePassword(conn, "app", vault.fromEnv("APP_PASSWORD"));
     */
    pgSetRolePassword(conn: PgConnOpts, roleName: string, password: string | SecretRef): Promise<{ rowsAffected: number }>;
    /**
     * Executes SQL Server SQL during apply/destroy.
     * @param conn Connection settings.
     * @param query Statement with @P1, @P2, ... placeholders where supported.
     * @param params Bound values; administrative DDL does not support parameters.
     * @returns Affected row count (administrative DDL reports zero).
     * @example await sql.mssqlExec(conn, "UPDATE settings SET enabled = @P1", [true]);
     */
    mssqlExec(conn: MssqlConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rowsAffected: number }>;
    /**
     * Runs conservative SELECT grammar: no functions, joins, CTEs, batches or SELECT INTO.
     * @param conn Connection settings.
     * @param query Simple SELECT, optionally with comparison predicates.
     * @param params Values bound as @P1, @P2, ... .
     * @returns At most 10,000 rows / 64 MiB; excess results fail.
     * @example const result = await sql.mssqlQuery(conn, "SELECT name FROM sys.databases WHERE name = @P1", ["app"]);
     */
    mssqlQuery(conn: MssqlConnOpts, query: string, params?: Array<string | number | boolean | null | SecretRef>): Promise<{ rows: Array<Record<string, unknown>> }>;
    /**
     * Creates/changes a SQL-auth login password, rendering DDL only in Rust.
     * @param conn Administrative connection.
     * @param name Login identifier, not SQL.
     * @param password Host-resolved secret handle.
     * @param create True creates a login; false alters its password.
     * @returns Affected row count, never the password.
     * @example await sql.mssqlLogin(conn, "app", vault.fromEnv("APP_PASSWORD"), true);
     */
    mssqlLogin(conn: MssqlConnOpts, name: string, password: SecretRef, create: boolean): Promise<{ rowsAffected: number }>;
  };
}
declare module "vael:realm/runner" {
  import type { SecretRef } from "vael:realm";
  /** Completed process result; nonzero exit codes are returned, not automatically thrown. */
  export interface RunResult { exitCode: number; stdout: string; stderr: string }
  /** Direct executable invocation (no implicit shell); readOnly is an assertion, not a sandbox. */
  export interface LocalRunOptions { cmd: string; args?: string[]; cwd?: string; env?: Record<string, string | SecretRef>; timeoutMs?: number; readOnly?: boolean }
  /** Remote shell invocation; credentials require secret handles and host trust must be explicit. */
  export interface SshRunOptions {
    host: string; port?: number; username: string;
    auth: { type: "key"; privateKey: SecretRef; passphrase?: SecretRef } | { type: "password"; password: SecretRef };
    /** OpenSSH known_hosts document text, not a file path. */
    knownHosts?: string; insecureAcceptHostKey?: boolean;
    cmd: string; env?: Record<string, string | SecretRef>; timeoutMs?: number; readOnly?: boolean;
  }
  export const runner: {
    /**
     * Runs a direct child process; load denies calls, plan requires readOnly:true.
     * Default deadline is 60s; each output stream is capped at 4 MiB.
     * Failure can leave effects; cancellation reaps the direct child, not its process tree.
     * @param opts Executable/args, environment and timeoutMs (1–86,400,000).
     * @returns Exit status and secret-redacted output; transport/deadline failures reject.
     * @example
     * import { runner } from "vael:realm/runner";
     * // Inside a lifecycle callback, not during module load:
     * const result = await runner.local({ cmd: "printf", args: ["demo"], readOnly: true });
     */
    local(opts: LocalRunOptions): Promise<RunResult>;
    /**
     * Runs a remote shell command with the same phase/deadline/output limits as local.
     * Closing the SSH connection cannot guarantee remote process termination.
     * @param opts Connection, secret-backed auth, knownHosts document and command.
     * @returns Exit status and redacted output; connection/deadline failures reject.
     * @example
     * import type { SshRunOptions } from "vael:realm/runner";
     * async function observeRemote(connection: Omit<SshRunOptions, "cmd" | "readOnly">) {
     *   return await runner.ssh({ ...connection, cmd: "printf demo", readOnly: true });
     * }
     */
    ssh(opts: SshRunOptions): Promise<RunResult>;
  };
}
declare module "vael:realm/vault" {
  import type { SecretRef, EphemeralSecretRef } from "vael:realm";
  export const vault: {
    /**
     * Synchronously resolves a vault URI through an embedder-configured driver.
     * Unavailable in the stock CLI.
     * @param uri Driver-specific secret URI.
     * @returns A secret handle, not plaintext.
     * @example
     * import { vault } from "vael:realm/vault";
     * const password = vault.getUri("nv://app/password");
     */
    getUri(uri: string): SecretRef;
    /**
     * Imports a required environment value without exposing plaintext to provider code.
     * @param varName Environment variable key.
     * @returns A secret handle; missing values fail.
     * @example const password = vault.fromEnv("APP_PASSWORD");
     */
    fromEnv(varName: string): SecretRef;
    /**
     * Imports standard AWS environment credentials.
     * @returns Access-key ID, sealed secret-access-key handle and optional ephemeral session token.
     * @example const credentials = vault.awsFromEnv();
     */
    awsFromEnv(): { accessKeyId: string; secretAccessKey: SecretRef; sessionToken: EphemeralSecretRef | null };
    /**
     * Imports standard Azure service-principal environment credentials.
     * @returns Tenant/client IDs and a sealed client-secret handle.
     * @example const credentials = vault.azureFromEnv();
     */
    azureFromEnv(): { tenantId: string; clientId: string; clientSecret: SecretRef };
  };
}
