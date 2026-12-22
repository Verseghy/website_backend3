/**
 * Which database the E2E helpers of `database.ts` write: the run's
 * `DATABASE_URL`, as `config/e2e.yaml` reads it, and otherwise that file's
 * default, and never a database that is not local, by the rule of backend3's
 * own guard (the tests of `src/domain/database_target.rs`). These tests open
 * no page and call no `psql`; `sign-out.spec.ts` writes the database through
 * `updateOneRow`.
 */
import { DEFAULT_E2E_DATABASE_URL, e2eDatabaseUrl } from "./database.ts"
import { expect, unguardedTest as test } from "./fixtures.ts"

test("writes config/e2e.yaml's default while DATABASE_URL is not set or empty", () => {
  expect(DEFAULT_E2E_DATABASE_URL).toBe(
    "postgres://loco:loco@localhost:5432/backend3_e2e"
  )
  expect(e2eDatabaseUrl({})).toBe(DEFAULT_E2E_DATABASE_URL)
  expect(e2eDatabaseUrl({ DATABASE_URL: undefined })).toBe(
    DEFAULT_E2E_DATABASE_URL
  )
  expect(e2eDatabaseUrl({ DATABASE_URL: "" })).toBe(DEFAULT_E2E_DATABASE_URL)
})

for (const url of [
  "postgres://loco:loco@localhost:5432/backend3_e2e_mine",
  "postgresql://loco:loco@127.0.0.1:5432/backend3_e2e_mine",
  "postgres://loco:loco@[::1]:5432/backend3_e2e_mine",
  "postgres://loco:loco@LocalHost/backend3_e2e_mine",
  "postgres://loco@localhost/backend3_e2e_mine?sslmode=disable",
  // A Unix socket, as the parameter and as the percent-encoded host.
  "postgres:///backend3_e2e_mine?host=/run/postgresql",
  "postgres://loco:loco@%2Frun%2Fpostgresql/backend3_e2e_mine",
  // Every host is local.
  "postgres://loco:loco@localhost/backend3_e2e_mine?host=LOCALHOST",
  "postgres:///backend3_e2e_mine?host=localhost&hostaddr=127.0.0.1",
  "postgres:///backend3_e2e_mine?hostaddr=::1",
]) {
  test(`writes the local database of DATABASE_URL=${url}`, () => {
    expect(e2eDatabaseUrl({ DATABASE_URL: url })).toBe(url)
  })
}

for (const [what, given, written] of [
  [
    // libpq ends the user part at the first @, and would connect to
    // db.example.org.
    "an @ in the user part",
    "postgres://a@db.example.org,b@localhost/backend3_e2e",
    "postgres://a%40db.example.org,b@localhost/backend3_e2e",
  ],
  [
    "an @ in the password",
    "postgres://loco:lo@co@localhost:5432/backend3_e2e",
    "postgres://loco:lo%40co@localhost:5432/backend3_e2e",
  ],
  [
    // Without a path, libpq looks for that @ in the query too.
    "an @ in the query and no path",
    "postgres://localhost?application_name=a@db.example.org",
    "postgres://localhost/?application_name=a@db.example.org",
  ],
  [
    // libpq knows no fragment, and would read the parameter in it.
    "a parameter in the fragment",
    "postgres://localhost/backend3_e2e?sslmode=disable#&host=db.example.org",
    "postgres://localhost/backend3_e2e?sslmode=disable",
  ],
] as const) {
  test(`gives psql a DATABASE_URL with ${what} so that it reads the checked host`, () => {
    expect(e2eDatabaseUrl({ DATABASE_URL: given })).toBe(written)
  })
}

for (const [what, url, message] of [
  ["no URI", "backend3_e2e", /DATABASE_URL is no URI/],
  ["another driver's URI", "mysql://loco@localhost/verseghy", /mysql:/],
  [
    "a host that is not local",
    "postgres://loco:loco@db.example.org:5432/backend3_e2e",
    /not local in its host/,
  ],
  // The driver would choose the host.
  ["no host", "postgres:///backend3_e2e", /names no host/],
  [
    "no host beside a user",
    "postgres:///backend3_e2e?user=loco",
    /names no host/,
  ],
  [
    "another loopback address",
    "postgres://loco:loco@127.0.0.2/backend3_e2e",
    /not local in its host/,
  ],
  [
    "a host that only decodes to a local name",
    "postgres://loco:loco@%6cocalhost/backend3_e2e",
    /not local in its host/,
  ],
  [
    "a host with a % that encodes nothing",
    "postgres://loco:loco@%2Frun%zz/backend3_e2e",
    /not local in its host/,
  ],
  [
    "several hosts",
    "postgres://loco:loco@localhost,db.example.org/backend3_e2e",
    /not local in its host/,
  ],
  [
    "another host after a socket",
    "postgres://loco:loco@%2Frun%2Cdb.example.org/backend3_e2e",
    /not local in its host/,
  ],
  [
    "another host after a socket in a parameter",
    "postgres:///backend3_e2e?host=/run/postgresql,db.example.org",
    /not local in its parameter host/,
  ],
  [
    "an empty host in a parameter",
    "postgres://localhost/backend3_e2e?host=",
    /not local in its parameter host/,
  ],
  [
    "another host in the second of two parameters",
    "postgres:///backend3_e2e?host=localhost&host=db.example.org",
    /not local in its parameter host/,
  ],
  [
    "the container network's name",
    "postgres://loco:loco@postgres:5432/backend3_e2e",
    /not local in its host/,
  ],
  [
    "another host in a parameter",
    "postgres://loco:loco@localhost/backend3_e2e?host=db.example.org",
    /not local in its parameter host/,
  ],
  [
    "another address in a parameter",
    "postgres://loco:loco@localhost/backend3_e2e?HOSTADDR=192.0.2.1",
    /not local in its parameter hostaddr/,
  ],
  [
    "a percent-encoded parameter name",
    "postgres://loco:loco@localhost/backend3_e2e?host%61ddr=192.0.2.1",
    /not local in its parameter hostaddr/,
  ],
  [
    "a service of pg_service.conf",
    "postgres://localhost/backend3_e2e?service=production",
    /parameter service/,
  ],
] as const) {
  test(`refuses DATABASE_URL with ${what}, naming it`, () => {
    expect(() => e2eDatabaseUrl({ DATABASE_URL: url })).toThrow(message)
    expect(() => e2eDatabaseUrl({ DATABASE_URL: url })).toThrow(/DATABASE_URL/)
  })
}

test("refuses a DATABASE_URL without showing its password", () => {
  expect(() =>
    e2eDatabaseUrl({
      DATABASE_URL: "postgres://loco:titok@db.example.org/backend3_e2e",
    })
  ).toThrow(/^(?!.*titok).*DATABASE_URL/)
})
