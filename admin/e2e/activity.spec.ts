/**
 * The activity log of all records, „Tevékenységnapló”, in a real browser
 * against backend3 (parity NEW-07; ADR 0011 §8), on a label: what is done to
 * it shows up in the log, the filters find it, and the links lead to the
 * record, to what a revision changed, to the trash and to the permanent
 * delete.
 *
 * It needs the seed account, an admin, and writes a label of its own
 * (`written-labels.ts`). Other tests write to the log at the same time, so
 * every list here is filtered to the label. What each filter matches, and the
 * client address of a sign-in, which the E2E server does not resolve
 * (`config/e2e.yaml`), are in `tests/requests/admin_activity.rs`.
 */
import { randomUUID } from "node:crypto"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { writtenLabelName } from "./written-labels.ts"

/** A time as ADR 0021 §5 writes it. */
const TIME = /^\d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}$/

test("the log leads to a label, its diff, its trash entry and its permanent delete", async ({
  page,
}) => {
  // Some nine pages, one after the other: with the browser slowed four times on
  // a busy machine that took from 53 to 100 seconds, so it gets three times the
  // default.
  test.slow()
  await signIn(page)
  const unique = randomUUID().slice(0, 8)
  const names = [1, 2].map((number) =>
    writtenLabelName(`${unique} napló ${number}`)
  )
  // The page's own `fetch` sends the session cookie and the admin's `Origin`.
  const send = (method: string, path: string, body?: object) =>
    page.evaluate(
      async ([method, path, body]) => {
        const answer = await fetch(`/api/admin/${path}`, {
          method,
          headers: { "Content-Type": "application/json" },
          body,
        })
        return { ok: answer.ok, text: await answer.text() }
      },
      [method, path, body && JSON.stringify(body)] as const
    )
  const created = await send("POST", "labels", {
    name: names[0],
    color: "#43A047",
  })
  expect(created.ok).toBe(true)
  const { id } = JSON.parse(created.text) as { id: number }

  // The label's second revision is a save of the form.
  await page.goto(`/admin/labels/${id}`)
  await page.getByRole("textbox", { name: /^Név/ }).fill(names[1])
  await page.getByRole("button", { name: "Mentés és szerkesztés" }).click()
  await expect(page.getByRole("heading", { name: names[1] })).toBeVisible()

  const rows = page.locator("tbody tr")
  const openLog = async () => {
    await page
      .locator('[data-sidebar="content"]')
      .getByRole("link", { name: "Tevékenységnapló", exact: true })
      .click()
    // Only the log has „Művelet”. The third opening starts on the trash, whose
    // own „Típus” stays in view until the log is rendered.
    await expect(page.getByRole("combobox", { name: "Művelet" })).toBeVisible()
    await page.getByRole("combobox", { name: "Típus" }).click()
    await page.getByRole("option", { name: "Címke", exact: true }).click()
    await page.getByRole("button", { name: "Szűrő hozzáadása" }).click()
    await page.getByRole("menuitemcheckbox", { name: /azonosítója/ }).click()
    await page
      .getByRole("textbox", { name: "Elem azonosítója" })
      .fill(String(id))
  }
  await openLog()
  await expect(rows).toHaveCount(2)
  const newest = rows.first().getByRole("cell")
  await expect(newest.nth(0)).toHaveText(TIME)
  await expect(page.getByRole("columnheader", { name: "IP-cím" })).toBeVisible()
  await expect(newest).toHaveText([
    TIME,
    SEED_ACCOUNT.name,
    "Módosítás",
    "Címke",
    names[1],
    "Név",
    "2. változat",
    // Only a sign-in or another account action has a client address.
    "",
  ])

  // The diff: the panel is open, and its table in view.
  await rows.first().getByRole("link", { name: "2. változat" }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/labels/${id}\\?revision=2$`))
  const comparison = page.getByRole("table", { name: "Összehasonlítás" })
  await expect(comparison).toBeInViewport()
  await expect(
    comparison.locator("tbody tr").first().getByRole("cell")
  ).toHaveText(names)

  // The panel's own list has to be there before the label is deleted: a
  // request still under way would answer 404, which the page guard reports.
  await expect(
    page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
  ).toHaveCount(2)
  expect((await send("DELETE", `labels/${id}`)).ok).toBe(true)
  await openLog()
  await expect(rows).toHaveCount(3)
  await page.getByRole("combobox", { name: "Művelet" }).click()
  await page.getByRole("option", { name: "Módosítás", exact: true }).click()
  await expect(rows).toHaveCount(1)
  await rows.first().getByRole("link", { name: names[1] }).click()
  await expect(page).toHaveURL(/\/admin\/trash\?/)
  await expect(rows).toHaveCount(1)
  await expect(rows.first()).toContainText(names[1])

  expect((await send("POST", `labels/${id}/purge`)).ok).toBe(true)
  await openLog()
  await expect(rows).toHaveCount(4)
  await rows.last().getByRole("link", { name: names[0] }).click()
  await expect(rows).toHaveCount(1)
  await expect(rows.first()).toContainText("Végleges törlés")
  await expect(rows.first().getByRole("link")).toHaveCount(0)
})
