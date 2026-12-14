/**
 * The password rule, shared by sign-up (`AuthForm.tsx`) and rotation (`AccountSecurity.tsx`).
 *
 * Must match `crypto::MIN_PASSWORD_LEN` in `apps/api/src/crypto.rs`; nothing checks this
 * automatically. A drift shows as the API refusing with its own sentence.
 */

/**
 * The shortest password either form accepts: twelve, with no composition rules.
 */
export const MIN_PASSWORD = 12;
