/** SQL Server bracket quoting. No control characters or empty identifiers. */
export function quoteBracketIdent(value: string): string {
  if (!value || /[\x00-\x1f\x7f-\x9f]/u.test(value))
    throw new Error("Invalid SQL identifier");
  return `[${value.replace(/]/g, "]]")}]`;
}
