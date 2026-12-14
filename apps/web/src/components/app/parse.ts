/**
 * Reading the API's `unknown` answers field by field, with stated fallbacks: a missing number is
 * zero, a missing string is null, a missing list is empty. Request failures are handled by each
 * screen's error state.
 */
import { field } from '../../lib/api';

/** A finite number, or the fallback. Truncated: counts are integers on the server. */
export function num(source: unknown, key: string, fallback = 0): number {
  const value = field(source, key);
  return typeof value === 'number' && Number.isFinite(value) ? Math.trunc(value) : fallback;
}

/** A non-empty string, or null. The empty string is treated as absent, because it renders as one. */
export function str(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

/** A boolean, or the fallback. Anything that is not a boolean is not a truthiness test. */
export function bool(source: unknown, key: string, fallback = false): boolean {
  const value = field(source, key);
  return typeof value === 'boolean' ? value : fallback;
}

/** An array of unknowns, or an empty one. */
export function list(source: unknown, key: string): readonly unknown[] {
  const value = field(source, key);
  return Array.isArray(value) ? value : [];
}

/** An array of strings, dropping anything that is not one. */
export function strings(source: unknown, key: string): readonly string[] {
  return list(source, key).filter((item): item is string => typeof item === 'string' && item.length > 0);
}

/** The top-level array of a list endpoint, whether it arrived bare or wrapped in a key. */
export function rows(data: unknown, key?: string): readonly unknown[] {
  if (Array.isArray(data)) return data;
  return key === undefined ? [] : list(data, key);
}
