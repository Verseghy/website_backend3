/**
 * The site settings, „Oldalbeállítások”, in a real browser against backend3
 * (parity NEW-03; SHR-13; ADR 0064): the one record, opened from the
 * sidebar and edited in place, with its list of phone numbers emptied,
 * filled, saved twice and shown in its history, the phones as text; and the
 * phone numbers that the server refuses, one with letters and one without a
 * digit, shown at their input in the list.
 *
 * It needs the seed account. The E2E database keeps the record from one run
 * to the next, and every save of a run is based on the version that the page
 * read, so the tests run one after another, and every value they check is
 * the run's own.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The record's endpoint. */
const SITE_SETTINGS_PATH = "/api/admin/site-settings"

/** The admin's path of the screen. */
const SCREEN = "/admin/site_settings"

// The refusals that the last two tests provoke: a phone number with letters
// and one without a digit.
test.use({
  expectedHttpErrors: [
    [{ status: 422, path: SITE_SETTINGS_PATH }],
    { scope: "test" },
  ],
})

// One record for every test: a save in one would make another's stale.
test.describe.configure({ mode: "serial" })

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the text inputs, and the number and label inputs of the phones.
 */
function inputs(page: Page) {
  return {
    address: page.getByRole("textbox", { name: "Postacím" }),
    contactEmail: page.getByRole("textbox", {
      name: "Kapcsolattartási e-mail-cím",
    }),
    footerEmail: page.getByRole("textbox", {
      name: "Visszajelzési e-mail-cím",
    }),
    omIdentifier: page.getByRole("textbox", { name: "OM-azonosító" }),
    numbers: page.getByRole("textbox", { name: /^Telefonszám/ }),
    labels: page.getByRole("textbox", { name: "Megnevezés", exact: true }),
  }
}

/**
 * Opens the screen from the sidebar and waits for the stored record.
 *
 * @param page - the test's page, signed in.
 */
async function open(page: Page) {
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Oldalbeállítások", exact: true })
    .click()
  await expect(page).toHaveURL(new RegExp(`${SCREEN}$`))
  await expect(
    page.getByRole("heading", { name: "Oldalbeállítások", exact: true })
  ).toBeVisible()
  await expect(inputs(page).address).toBeEditable()
}

/**
 * Removes every phone of the form, whatever an earlier run saved.
 *
 * @param page - the test's page.
 */
async function removePhones(page: Page) {
  const remove = page.getByRole("button", { name: "Eltávolítás", exact: true })
  while ((await remove.count()) > 0) {
    await remove.first().click()
  }
  await expect(inputs(page).numbers).toHaveCount(0)
}

/**
 * Adds a phone at the end of the list.
 *
 * @param page - the test's page.
 * @param number - its number.
 * @param label - its label, if it has one.
 */
async function addPhone(page: Page, number: string, label?: string) {
  const { numbers, labels } = inputs(page)
  const count = await numbers.count()
  await page.getByRole("button", { name: "Hozzáadás", exact: true }).click()
  await expect(numbers).toHaveCount(count + 1)
  await numbers.nth(count).fill(number)
  if (label !== undefined) {
    await labels.nth(count).fill(label)
  }
}

/**
 * Presses „Mentés” and waits for the server's answer. With the keyboard, as
 * in `dishes.spec.ts`: the notice of a refused save lies over the button.
 *
 * @param page - the test's page.
 * @returns the answer's status and body.
 */
async function save(page: Page) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === SITE_SETTINGS_PATH &&
      response.request().method() === "PUT"
  )
  await page.getByRole("button", { name: "Mentés", exact: true }).press("Enter")
  const response = await answer
  return { status: response.status(), body: (await response.json()) as unknown }
}

/**
 * The rows of a table of the history panel, without its header.
 *
 * @param page - the test's page.
 * @param name - the table's name.
 * @returns the rows.
 */
const historyRows = (page: Page, name: string) =>
  page.getByRole("table", { name, exact: true }).locator("tbody tr")

test.describe("the „Oldalbeállítások”", () => {
  test("save the record in place twice, the phones in their order, and show both saves in its history", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const address = `6000 Kecskemét, E2E utca ${unique}.`
    const { contactEmail, footerEmail, omIdentifier, numbers, labels } =
      inputs(page)
    await signIn(page)
    await open(page)
    // The screen saves in place: no list to go back to, no new record, no
    // delete.
    for (const name of [
      "Mentés és vissza",
      "Mentés és szerkesztés",
      "Mentés és új",
      "Törlés",
    ]) {
      await expect(page.getByRole("button", { name, exact: true })).toHaveCount(
        0
      )
    }

    await inputs(page).address.fill(` ${address} `)
    await contactEmail.fill(`iroda-${unique}@example.test`)
    await footerEmail.fill("")
    // The leading zero is kept (SHR-13).
    await omIdentifier.fill("035992")
    await removePhones(page)
    await addPhone(page, "56/514-953", `Titkárság ${unique}`)
    await addPhone(page, "+36 (20) 540-4896")
    expect(await save(page)).toMatchObject({
      status: 200,
      body: {
        id: 1,
        address,
        phones: [
          { number: "56/514-953", label: `Titkárság ${unique}` },
          { number: "+36 (20) 540-4896", label: null },
        ],
        contact_email: `iroda-${unique}@example.test`,
        footer_email: null,
        om_identifier: "035992",
      },
    })
    // The page stays, with the record as stored.
    await expect(page).toHaveURL(new RegExp(`${SCREEN}$`))
    await expect(inputs(page).address).toHaveValue(address)

    // The second save drops the first phone and labels the other.
    await page
      .getByRole("button", { name: "Eltávolítás", exact: true })
      .first()
      .click()
    await expect(numbers).toHaveCount(1)
    await labels.first().fill("Porta")
    expect(await save(page)).toMatchObject({
      status: 200,
      body: { phones: [{ number: "+36 (20) 540-4896", label: "Porta" }] },
    })

    // A reload reads the record from the server.
    await page.reload()
    await expect(inputs(page).address).toHaveValue(address)
    await expect(numbers).toHaveCount(1)
    await expect(numbers.first()).toHaveValue("+36 (20) 540-4896")
    await expect(labels.first()).toHaveValue("Porta")
    await expect(omIdentifier).toHaveValue("035992")

    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const revisions = historyRows(page, "Változatok")
    await expect(revisions.first()).toContainText(SEED_ACCOUNT.name)
    await expect(revisions.first()).toContainText("Módosítás")
    // The phones as text, before and after the second save.
    const compared = historyRows(page, "Összehasonlítás")
    await expect(compared.filter({ hasText: "Telefonszámok" })).toContainText(
      `56/514-953 (Titkárság ${unique}), +36 (20) 540-4896` +
        "+36 (20) 540-4896 (Porta)"
    )
    const entries = historyRows(page, "Tevékenységnapló")
    await expect(entries.first()).toContainText("Módosítás")
  })

  // A number with letters, and one of the allowed punctuation alone, which
  // has no digit (research: DECISIONS R59 (D267)): one code and one message
  // for the whole format.
  for (const [what, number] of [
    ["with letters", "56/514-953 mellék"],
    ["without a digit", "( )"],
  ] as const) {
    test(`refuse a phone number ${what} at its input, and save nothing`, async ({
      page,
    }) => {
      const { numbers } = inputs(page)
      await signIn(page)
      await open(page)
      const stored = await numbers.count()
      await addPhone(page, number)
      expect(await save(page)).toMatchObject({
        status: 422,
        body: {
          error: "site_settings.phone_invalid",
          field: `phones.${String(stored)}.number`,
        },
      })
      await expect(numbers.nth(stored)).toHaveAccessibleDescription(
        /A telefonszámban legalább egy számjegynek kell lennie, és csak számjegy, szóköz és a \+ \( \) \/ - jelek lehetnek/
      )
      // Nothing was saved: a reload shows the phones as they were.
      await page.reload()
      await expect(numbers).toHaveCount(stored)
    })
  }
})
