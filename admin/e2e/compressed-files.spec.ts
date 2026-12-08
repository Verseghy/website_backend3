/**
 * The compressed copies of the admin build (ADR 0055), from the Vite build
 * that wrote them to the browser: backend3 sends the copy that a client
 * accepts, and its content is the file's. The request tests
 * (`tests/requests/admin_ui.rs`) cover every `Accept-Encoding` against a
 * fixture; here every text file of the real `dist/` is asked for. No test
 * signs in.
 */
import { readdir, readFile } from "node:fs/promises"
import { get, type IncomingHttpHeaders } from "node:http"
import { fileURLToPath } from "node:url"
import { brotliDecompressSync, gunzipSync } from "node:zlib"

import { getsCopies } from "../scripts/precompress.mjs"
import { expect, test } from "./fixtures.ts"

/** The build that the running backend3 serves. */
const DIST = fileURLToPath(new URL("../dist/", import.meta.url))

/** The copies of a text file. */
const COPIES = [
  { suffix: ".br", encoding: "br", decode: brotliDecompressSync },
  { suffix: ".gz", encoding: "gzip", decode: gunzipSync },
]

/**
 * Sends a GET request with Node's own client, which, unlike Playwright's,
 * leaves the body as it was sent.
 *
 * @param url - the absolute address.
 * @param encoding - the `Accept-Encoding` header.
 * @returns the status, the headers and the raw body.
 */
async function fetchRaw(
  url: string,
  encoding: string
): Promise<{ status?: number; headers: IncomingHttpHeaders; body: Buffer }> {
  return new Promise((resolve, reject) => {
    get(url, { headers: { "accept-encoding": encoding } }, (response) => {
      const chunks: Buffer[] = []
      response.on("data", (chunk: Buffer) => chunks.push(chunk))
      response.on("error", reject)
      response.on("end", () => {
        const { statusCode: status, headers } = response
        resolve({ status, headers, body: Buffer.concat(chunks) })
      })
    }).on("error", reject)
  })
}

test("backend3 sends every text file of the build as the copy a client accepts", async ({
  baseURL,
}) => {
  const files = (await readdir(DIST, { recursive: true }))
    .filter(getsCopies)
    .sort()
  expect(files).toContain("index.html")
  expect(files.some((file) => /^assets\/index-.+\.js$/.test(file))).toBe(true)

  for (const file of files) {
    const content = await readFile(DIST + file)
    const url = `${baseURL}/${file}`
    const plain = await fetchRaw(url, "identity")
    expect(plain.status, file).toBe(200)
    expect(plain.body.equals(content), file).toBe(true)

    for (const { suffix, encoding, decode } of COPIES) {
      const { headers, body } = await fetchRaw(url, encoding)
      expect(headers, file + suffix).toMatchObject({
        "content-encoding": encoding,
        "content-length": String(body.length),
        "content-type": plain.headers["content-type"],
        "last-modified": plain.headers["last-modified"],
        vary: "accept-encoding",
      })
      expect(body.equals(await readFile(DIST + file + suffix))).toBe(true)
      expect(decode(body).equals(content), file + suffix).toBe(true)
    }
  }
})

test.describe("in the browser", () => {
  // The session check of a visitor without a session, as in
  // licence-notices.spec.ts.
  test.use({
    expectedHttpErrors: [{ status: 401, path: "/api/admin/auth/me" }],
  })

  test("the admin starts from the Brotli copies", async ({ page }) => {
    const encodings = new Map<string, string | null>()
    page.on("response", async (response) => {
      const type = response.request().resourceType()
      if (["document", "script", "stylesheet"].includes(type)) {
        encodings.set(type, await response.headerValue("content-encoding"))
      }
    })
    await page.goto("/admin")
    await expect(page.getByTestId("sign-in-page")).toBeVisible()
    await expect
      .poll(() => Object.fromEntries(encodings))
      .toEqual({ document: "br", script: "br", stylesheet: "br" })
  })
})
