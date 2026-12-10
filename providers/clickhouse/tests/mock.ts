/// <reference path="../../types/vael-realm.d.ts" />
import type { HttpRequestOptions, HttpResponse } from "vael:realm/http";
import type { ResourceContext, ResourceHandle } from "vael:realm";

interface Definition<I, S> {
  inputs: I;
  create(ctx: ResourceContext<I, S>): unknown;
  read?(ctx: ResourceContext<I, S>): unknown;
  update?(ctx: ResourceContext<I, S>): unknown;
  delete?(ctx: ResourceContext<I, S>): unknown;
}
const definitions = new Map<string, unknown>();
export const requests: HttpRequestOptions[] = [];
export const responses: Array<
  { status?: number; json?: unknown; text?: string }
> = [];
export const realm = {
  resource<I, S>(fqn: string, definition: Definition<I, S>): ResourceHandle {
    definitions.set(fqn, definition);
    return { fqn, output: (key) => ({ $vaelRef: fqn, path: [key] }) };
  },
};
/** Return a captured declaration to exercise its public lifecycle hooks through host capabilities. */
export function declaration<I, S>(fqn: string): Definition<I, S> {
  return definitions.get(fqn) as Definition<I, S>;
}
export const http = {
  request(options: HttpRequestOptions): Promise<HttpResponse> {
    requests.push(options);
    const next = responses.shift();
    if (!next)
      throw new Error("Unexpected HTTP request");
    const status = next.status ?? 200;
    return Promise.resolve({
      status,
      ok: status >= 200 && status < 300,
      notModified: false,
      headers: {},
      text: next.text ?? "",
      json: next.json ?? null,
    });
  },
  get(url: string, options: HttpRequestOptions = {}) {
    return this.request({ ...options, url, method: "GET" });
  },
  post(url: string, options: HttpRequestOptions = {}) {
    return this.request({ ...options, url, method: "POST" });
  },
};
