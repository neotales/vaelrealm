import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";

export interface ClickHouseAuth {
  baseUrl: string;
  username: string;
  password: SecretRef;
}
/** Quote one ClickHouse identifier; the result cannot escape its identifier context. */
export function quoteIdent(value: string): string {
  if (!value || value.includes("\0")) {
    throw new Error("Invalid ClickHouse identifier");
  }
  return `\`${value.replace(/\\/g, "\\\\").replace(/`/g, "\\`")}\``;
}
/** Execute SQL over the ClickHouse HTTP interface with host-resolved credentials. */
export async function query(
  config: ClickHouseAuth,
  sql: string,
): Promise<Array<Record<string, unknown>>> {
  const r = await http.post(`${config.baseUrl.replace(/\/$/, "")}/`, {
    headers: {
      "X-ClickHouse-User": config.username,
      "X-ClickHouse-Key": config.password,
    },
    body: sql,
  });
  if (!r.ok)
    throw new Error(`ClickHouse request failed (${r.status})`);
  if (!r.text.trim())
    return [];
  const json = r.json as { data?: Array<Record<string, unknown>> } | null;
  return json?.data ?? [];
}

/** Execute a SELECT using GET so plan/drift reads obey the host read-only policy. */
export async function queryRead(
  config: ClickHouseAuth,
  sql: string,
): Promise<Array<Record<string, unknown>>> {
  if (!/^\s*SELECT\b/i.test(sql)) {
    throw new Error("CLICKHOUSE_READ: expected SELECT");
  }
  const r = await http.get(
    `${config.baseUrl.replace(/\/$/, "")}/?query=${
      encodeURIComponent(sql)
    }&default_format=JSON`,
    {
      headers: {
        "X-ClickHouse-User": config.username,
        "X-ClickHouse-Key": config.password,
      },
    },
  );
  if (!r.ok)
    throw new Error(`ClickHouse read failed (${r.status})`);
  const data = (r.json as { data?: Array<Record<string, unknown>> } | null)
    ?.data;
  if (!Array.isArray(data)) {
    throw new Error("CLICKHOUSE_RESPONSE: missing JSON data");
  }
  return data;
}
