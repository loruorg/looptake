/**
 * The two ceilings `POST /posts/import` enforces. Kept apart from api-spec.ts so the import screen
 * can read them without bundling the whole spec. apps/api pins both to the Rust limits by reading
 * this file, so both must stay plain decimal literals.
 */

/** Most rows one imported file may carry. */
export const IMPORT_MAX_ROWS = 100;

/** Most KiB of CSV one import may carry. */
export const IMPORT_MAX_KIB = 512;

/** The same ceiling in bytes. */
export const IMPORT_MAX_BYTES = IMPORT_MAX_KIB * 1024;
