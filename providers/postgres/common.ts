/** Quote an SQL identifier, rejecting control characters. */
export function quoteIdent(value: string): string {
  if (!value || /[\x00-\x1f\x7f]/.test(value))
    throw new Error("Invalid SQL identifier");
  return `"${value.replace(/"/g, '""')}"`;
}
