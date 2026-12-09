/**
 * The authenticator app of the two-factor E2E test: the six-digit TOTP code
 * of a base32 secret at an instant, as RFC 6238 computes it with the
 * settings that backend3 uses (ADR 0006 §6: HMAC-SHA-1, 6 digits, 30-second
 * steps from the Unix epoch). The test reads the secret from the page, as a
 * person types it into an app, and computes the code here, so that the
 * server's check meets an independent implementation.
 */
import { createHmac } from "node:crypto"

/** The length of one step, in milliseconds. */
export const STEP_MS = 30_000

/** RFC 4648 base32, the alphabet of the secret's text. */
const BASE32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"

/**
 * Decodes RFC 4648 base32 text without padding.
 *
 * @param text - the secret's text, upper case, without spaces.
 * @returns the bytes it encodes.
 * @throws {Error} on a character outside the alphabet.
 */
function base32Bytes(text: string): Buffer {
  const bytes: number[] = []
  let buffer = 0
  let bits = 0
  for (const char of text) {
    const value = BASE32.indexOf(char)
    if (value === -1) {
      throw new Error(`not base32: ${JSON.stringify(char)} in the secret`)
    }
    buffer = ((buffer << 5) | value) & 0xffff
    bits += 5
    if (bits >= 8) {
      bits -= 8
      bytes.push((buffer >> bits) & 0xff)
    }
  }
  return Buffer.from(bytes)
}

/**
 * The code of `secret` for the step that holds `instant`.
 *
 * @param secret - the secret as the page shows it, base32.
 * @param instant - milliseconds since the Unix epoch, not before it.
 * @returns six digits, with leading zeros.
 * @throws {Error} on a secret that is not base32.
 * @throws {RangeError} on an instant before the epoch, which has no step.
 */
export function totpCode(secret: string, instant: number): string {
  const counter = Buffer.alloc(8)
  counter.writeBigUInt64BE(BigInt(Math.floor(instant / STEP_MS)))
  const mac = createHmac("sha1", base32Bytes(secret)).update(counter).digest()
  // RFC 4226 §5.3: dynamic truncation.
  const offset = mac[mac.length - 1] & 0x0f
  const binary = mac.readUInt32BE(offset) & 0x7fffffff
  return String(binary % 1_000_000).padStart(6, "0")
}

/**
 * A code that no step from two before `instant` to two after it has, so the
 * server refuses it whichever step it last accepted, also when a step ends
 * between this call and the server's check (its window is its own step and
 * one on each side, ADR 0006 §6, "Clock skew").
 *
 * @param secret - the secret as the page shows it, base32.
 * @param instant - milliseconds since the Unix epoch, at least a minute
 *   after it.
 * @returns six digits.
 */
export function wrongTotpCode(secret: string, instant: number): string {
  const window = [-2, -1, 0, 1, 2].map((step) =>
    totpCode(secret, instant + step * STEP_MS)
  )
  let candidate = Number(window[2])
  do {
    candidate = (candidate + 1) % 1_000_000
  } while (window.includes(String(candidate).padStart(6, "0")))
  return String(candidate).padStart(6, "0")
}
