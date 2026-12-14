/**
 * Handing a file to the browser. Used by `TotpEnrol` (recovery codes) and `Analytics` (CSV export).
 */

/**
 * Save `blob` under `filename`. The object URL is revoked right after the click, which is safe
 * because the browser already holds the data.
 */
export function saveBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.click();
  URL.revokeObjectURL(url);
}
