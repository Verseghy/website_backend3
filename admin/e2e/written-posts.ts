/**
 * The posts that E2E tests write, through the API or the post form, beside the
 * seeded ones of `seed-posts.ts`.
 *
 * - **Their titles** hold none of the terms that `posts.spec.ts` searches for
 *   at the same time, over the same posts.
 * - **They are deleted for good after each test** ({@link purgePosts}), in an
 *   `afterEach`, which runs also when a time limit cut the test off, before
 *   the test's authors: an author that a post has, live or in the trash,
 *   cannot be deleted for good (ADR 0011 §6). A post's purge takes its images
 *   with it, which the media folder of another checkout that shares the
 *   database does not have. So a test that ends on a post's edit page
 *   waits until the page has read the post's body and link
 *   ({@link expectPostFormRead}): a read still under way after the delete
 *   answers `404`.
 */
import { randomUUID } from "node:crypto"
import { readFile } from "node:fs/promises"

import { expect, type Page } from "@playwright/test"

import { imageFixture } from "./image-field.ts"

/**
 * A unique title for a written post.
 *
 * @returns the title, which ends in eight random characters.
 */
export function writtenPostTitle(): string {
  return `E2E lomtárbejegyzés ${randomUUID().slice(0, 8)}`
}

/**
 * Creates a draft without a body through the API, as the post form's create
 * does (the server's create takes no body). It writes an index image, so the
 * spec runs `createMediaRoot` first (`image-field.ts`).
 *
 * @param page - the signed-in page.
 * @returns the draft's id, which the test deletes ({@link purgePosts}).
 */
export async function createDraft(page: Page): Promise<number> {
  const buffer = await readFile(imageFixture("gif/still.gif"))
  const fields = JSON.stringify({
    title: writtenPostTitle(),
    description: null,
    date: "2026-12-01",
    label_ids: [],
    author_id: null,
    color: "#8E24AA",
    featured: false,
    published: false,
  })
  const response = await page.request.post("/api/admin/posts", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    multipart: {
      fields,
      file: { name: "kep.gif", mimeType: "image/gif", buffer },
    },
  })
  expect(response.status()).toBe(201)
  const { id } = (await response.json()) as { readonly id: number }
  return id
}

/**
 * Creates a draft through the API whose body links files of the media library,
 * so that the library's dialogs name it or count its links.
 *
 * @param page - the signed-in page.
 * @param written - the ids of the posts that the test has written, for
 *   {@link purgePosts}. The draft's is added before its body is saved, so that
 *   a refused save leaves no draft behind.
 * @param links - the addresses that the body links, one paragraph each.
 * @returns the draft's title.
 */
export async function writeLinkingDraft(
  page: Page,
  written: number[],
  links: readonly string[]
): Promise<string> {
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  const title = writtenPostTitle()
  const fields = {
    title,
    description: null,
    date: "2026-12-01",
    label_ids: [],
    author_id: null,
    color: "#1E88E5",
    featured: false,
    published: false,
  }
  // A new post brings its index image with it (POS-H13).
  const created = await page.request.fetch("/api/admin/posts", {
    method: "POST",
    headers,
    multipart: {
      fields: JSON.stringify(fields),
      file: {
        name: "kep.gif",
        mimeType: "image/gif",
        buffer: await readFile(imageFixture("gif/still.gif")),
      },
    },
  })
  expect(created.status(), "the draft's create").toBe(201)
  const { id, version, index_image, images } = (await created.json()) as {
    id: number
    version: string
    index_image: string | null
    images: string[]
  }
  written.push(id)
  const content = links
    .map((link, index) => `<p><a href="${link}">Melléklet ${index + 1}</a></p>`)
    .join("")
  const saved = await page.request.put(`/api/admin/posts/${id}`, {
    headers,
    data: { ...fields, index_image, images, content, version },
  })
  expect(saved.status(), "the draft's body").toBe(200)
  return title
}

/**
 * Deletes posts for good, whether they are live, in the trash or already
 * gone.
 *
 * @param page - the page of the test, signed in as the seed account.
 * @param ids - the posts' ids.
 */
export async function purgePosts(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const post = `/api/admin/posts/${id}`
    // `404` for a post that the test itself moved already.
    const deleted = await page.request.delete(post, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${post}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}

/** The name of the link's copy button, by the post's state. */
const COPY_LINK = {
  preview: "Előnézeti link másolása",
  public: "Link másolása",
} as const

/**
 * Waits until a post's edit page, for an account that may edit the post, has
 * read what its form reads beside the record: the post's body, which the
 * body editor shows and opens for typing once it is read, and
 * the post's link, which the „Közzététel” tab shows with its copy button,
 * also while the tab is closed. Both are read when the page opens or is
 * reloaded, the link also after a save that publishes or unpublishes the
 * post or gives a draft its first author, and the body for a newer version
 * of the post. A test calls it before it ends on such a page: its
 * `afterEach` deletes the post, and a read still under way would then
 * answer `404`, which the console guard reports (`fixtures.ts`).
 *
 * @param page - the test's page, on the edit page of a post.
 * @param link - the link that the post has once it is read: `preview` for a
 *   draft (whose copy button is there, disabled, also without an author),
 *   `public` for a published post. A save that changed it is read again, so
 *   this tells the new link from the old one.
 */
export async function expectPostFormRead(
  page: Page,
  link: keyof typeof COPY_LINK = "preview"
): Promise<void> {
  // The closed tabs stay mounted (`src/resources/FormTabs.tsx`), hidden.
  const hidden = { exact: true, includeHidden: true } as const
  // Read only also while a newer version's body is read.
  await expect(
    page.getByRole("textbox", { ...hidden, name: "Tartalom" })
  ).toHaveAttribute("contenteditable", "true")
  await expect(
    page.getByRole("button", { ...hidden, name: COPY_LINK[link] })
  ).toBeAttached()
}
