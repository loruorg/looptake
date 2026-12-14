/** Seats that hold no write scope: they read, decide and comment, and create nothing. */
const READ_ONLY_SEATS: ReadonlySet<string> = new Set(['client', 'reviewer']);

/**
 * True when the seat can create, edit and publish content (`workspaces:write`).
 *
 * Unknown and unread seats answer true: this only hides controls, and the API still refuses.
 */
export function seatCreates(role: string | null): boolean {
  return role === null || !READ_ONLY_SEATS.has(role);
}
