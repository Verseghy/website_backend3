/**
 * The account forms in a real browser against backend3 (parity RBAC-02; ADR
 * 0006 §5, §7; SHR-18, NEW-06): an account created, its taken address refused
 * at the input in Hungarian, its name, roles and extra permissions changed and
 * brought back from the history; and one's own address, roles and permissions,
 * which the form shows read only and the server refuses to change (ADR 0007
 * §6).
 *
 * It needs the seed account, which it never changes. Accounts have no
 * permanent delete (their anonymisation comes with its own slice), so the one
 * that a run creates stays in the local E2E database. Its name sorts after the
 * seed account's, which `users.spec.ts` looks for on the first page of the
 * list, and holds none of the terms that it searches for.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"

// The taken address of the first test.
test.use({
  expectedHttpErrors: [[{ status: 409, path: USERS_PATH }], { scope: "test" }],
})

/**
 * The form's two inputs.
 *
 * @param page - the test's page.
 * @returns the name's input and the address's.
 */
function inputs(page: Page) {
  return {
    name: page.getByRole("textbox", { name: /^Név/ }),
    email: page.getByRole("textbox", { name: /^E-mail-cím/ }),
  }
}

/**
 * Clicks a save button and waits for the server's answer.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(USERS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).click()
  const response = await answer
  return { status: response.status(), body: (await response.json()) as unknown }
}

/**
 * Opens the list, searched for `term`.
 *
 * @param page - the test's page, signed in.
 * @param term - the search.
 */
async function openSearched(page: Page, term: string) {
  const filter = encodeURIComponent(JSON.stringify({ q: term }))
  await page.goto(`/admin/users?filter=${filter}`)
}

test.describe("the account forms", () => {
  test("create an account, refuse its address a second time, give it a role and a permission, and take them back from the history", async ({
    page,
  }) => {
    const code = randomUUID().slice(0, 8)
    const created = `Zsófi Minta ${code}`
    const renamed = `Zsuzsi Minta ${code}`
    const address = `zs-${code}@example.org`
    const { name, email } = inputs(page)
    const writer = page.getByRole("checkbox", { name: "Író", exact: true })
    const media = page.getByRole("checkbox", {
      name: "Médiatár kezelése",
      exact: true,
    })

    await signIn(page)
    await openSearched(page, code)
    await page.getByRole("link", { name: "Új", exact: true }).click()
    await expect(
      page.getByRole("heading", { name: "Felhasználó létrehozása" })
    ).toBeVisible()
    // What comes next: a new account has no password.
    await expect(page.getByText("adj ki hozzá")).toBeVisible()

    // The seed account's address, in another case.
    const taken = SEED_ACCOUNT.email.toUpperCase()
    await name.fill(`  ${created} `)
    await email.fill(taken)
    const refused = await save(page, "Mentés és vissza", "POST")
    expect(refused.status).toBe(409)
    await expect(email).toHaveAccessibleDescription(
      `A(z) „${taken}” címmel már van másik fiók. Adj meg másik e-mail-címet!`
    )
    await email.fill(address)
    expect(await save(page, "Mentés és vissza", "POST")).toMatchObject({
      status: 201,
      body: { name: created, email: address, roles: [], active: true },
    })

    // The list is still searched for the new account, whose page leads to the
    // form.
    await page.getByRole("link", { name: created, exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/users\/\d+\/show$/)
    await expect(page.getByText("Soha nem lépett be")).toBeVisible()
    await page.getByRole("link", { name: "Szerkesztés", exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/users\/\d+$/)
    await expect(email).toHaveValue(address)
    await name.fill(renamed)
    await writer.check()
    await media.check()
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: {
        name: renamed,
        email: address,
        roles: ["writer"],
        extra_permissions: ["manage media"],
      },
    })

    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 1. változat",
      })
      .click()
    await expect(name).toHaveValue(created)
    await expect(writer).not.toBeChecked()
    await expect(media).not.toBeChecked()
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { name: created, email: address, roles: [], extra_permissions: [] },
    })
    const entries = page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
    // The newest first: an entry for each changed list, after the save's own.
    for (const [index, text] of [
      "Egyéni jogosultságok módosítása",
      "Szerepkörök módosítása",
      "Visszaállítás egy korábbi változatra",
    ].entries()) {
      await expect(entries.nth(index)).toContainText(text)
      await expect(entries.nth(index)).toContainText("3. változat")
    }
    await page.reload()
    await expect(name).toHaveValue(created)
    await expect(writer).not.toBeChecked()
  })

  test("show one's own address, roles and permissions read only, and the server refuses to change them", async ({
    page,
  }) => {
    const { name, email } = inputs(page)
    await signIn(page)
    await openSearched(page, SEED_ACCOUNT.email)
    await page
      .getByRole("link", { name: SEED_ACCOUNT.name, exact: true })
      .click()
    await page.getByRole("link", { name: "Szerkesztés", exact: true }).click()
    await expect(email).toHaveValue(SEED_ACCOUNT.email)
    await expect(email).toHaveAttribute("readonly")
    await expect(name).toBeEditable()
    const boxes = page.getByRole("checkbox")
    await expect(boxes).toHaveCount(20)
    await expect(page.getByRole("checkbox", { disabled: false })).toHaveCount(0)
    await expect(
      page.getByRole("checkbox", { name: "Adminisztrátor", exact: true })
    ).toBeChecked()

    const id = /\/(\d+)$/.exec(new URL(page.url()).pathname)?.[1]
    // Based on the stored version, so that the guards, not ADR 0064, refuse.
    const stored = await page.request.get(`${USERS_PATH}/${id}`)
    const { version } = (await stored.json()) as { version: string }
    const own = {
      version,
      name: SEED_ACCOUNT.name,
      email: SEED_ACCOUNT.email,
      roles: ["admin"],
      extra_permissions: [],
    }
    for (const [change, error, field] of [
      [{ email: "masik@example.org" }, "user.own_email", "email"],
      [{ roles: [] }, "user.own_grants", "roles"],
    ] as const) {
      const answer = await page.request.put(`${USERS_PATH}/${id}`, {
        data: { ...own, ...change },
        // A write with the session cookie needs the admin's origin (ADR 0044).
        headers: { Origin: new URL(page.url()).origin },
      })
      expect(answer.status()).toBe(403)
      expect(await answer.json()).toMatchObject({ error, field })
    }

    await page
      .getByRole("main")
      .getByRole("link", { name: "Fiókom", exact: true })
      .click()
    await expect(page).toHaveURL(/\/admin\/account$/)
    await expect(email).toHaveValue(SEED_ACCOUNT.email)
  })
})
