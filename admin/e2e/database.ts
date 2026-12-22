/**
 * Changes one row of the E2E database, for a state that a test needs and no
 * admin route makes. It needs `psql` on the PATH.
 *
 * The database is the one that backend3 serves the E2E run from: the
 * `DATABASE_URL` of the environment when it is set, as `config/e2e.yaml`
 * reads it, and otherwise that file's default, `backend3_e2e` on
 * `localhost:5432`. So a run on a database of its own writes that database,
 * never the shared `backend3_e2e`. As backend3 refuses a database that is
 * not local in `e2e` (ADR 0024 §4, layer 3), the helper refuses one too,
 * before `psql` runs.
 */
import { execFile } from "node:child_process"
import { promisify } from "node:util"

/** `config/e2e.yaml`'s database when `DATABASE_URL` is not set. */
export const DEFAULT_E2E_DATABASE_URL =
  "postgres://loco:loco@localhost:5432/backend3_e2e"

/**
 * The host names and addresses that count as local, the short list of
 * backend3's own database guard (`src/domain/database_target.rs`); a Unix
 * socket, a host that starts with `/`, does too.
 */
const LOCAL_HOSTS = new Set(["localhost", "127.0.0.1", "::1", "[::1]"])

/** The query parameters of a PostgreSQL URI that name a host or an address. */
const HOST_PARAMETERS = new Set(["host", "hostaddr"])

/**
 * Whether a host counts as local.
 *
 * @param host - one host, percent-decoded.
 * @returns `true` for one of {@link LOCAL_HOSTS} and for a socket directory.
 *   A value with a comma is never local: libpq reads it as several hosts,
 *   of which only the first need be a socket.
 */
function isLocalHost(host: string): boolean {
  return host.startsWith("/")
    ? !host.includes(",")
    : LOCAL_HOSTS.has(host.toLowerCase())
}

/**
 * The host in a URI's authority as {@link isLocalHost} takes it: a Unix
 * socket's directory is percent-encoded there (`%2Frun%2Fpostgresql`), and
 * only that is decoded, as backend3's guard does.
 *
 * @param hostname - the authority's host, as `URL` gives it.
 * @returns the socket's directory, or the host as written.
 */
function authorityHost(hostname: string): string {
  try {
    const decoded = decodeURIComponent(hostname)
    return decoded.startsWith("/") ? decoded : hostname
  } catch {
    // A `%` that encodes nothing, which no local host holds.
    return hostname
  }
}

/**
 * The database that the E2E helpers write.
 *
 * The rule is the one of backend3's own guard, so a `DATABASE_URL` that an
 * E2E server starts on is one that the helpers write: every host that the
 * URI names, in its authority and in its `host` and `hostaddr` parameters,
 * is local, and it names one, because the driver would otherwise choose it.
 * Two things that only libpq reads are refused on top: `service`, which
 * takes the server from `pg_service.conf`, and several hosts in one value.
 *
 * @param env - the environment of the run; only its `DATABASE_URL` is read.
 *   An empty one counts as not set, as `config/e2e.yaml`'s default does.
 * @returns the URI that `psql` connects to: the given one as `URL` writes
 *   it, never the text itself. libpq ends the user part at the first `@` and
 *   `URL` at the last, and libpq knows no fragment, so in the text it could
 *   read another host than the one checked here. `URL` writes an `@` of the
 *   user part as `%40`; with a path and without a fragment, both read the
 *   same.
 * @throws {Error} naming `DATABASE_URL`, never its value, which may hold a
 *   password: when it is not a `postgres://` or `postgresql://` URI, when it
 *   names no host or one that is not local, or when it names a `service`.
 */
export function e2eDatabaseUrl(env: {
  readonly DATABASE_URL?: string
}): string {
  const given = env.DATABASE_URL ?? ""
  if (given === "") {
    return DEFAULT_E2E_DATABASE_URL
  }
  let url: URL
  try {
    url = new URL(given)
  } catch {
    throw new Error(
      "DATABASE_URL is no URI: give the E2E database as postgres://user:password@localhost:5432/name, or unset it for backend3_e2e"
    )
  }
  if (url.protocol !== "postgres:" && url.protocol !== "postgresql:") {
    throw new Error(
      `DATABASE_URL names a ${url.protocol} URI: the E2E helpers write PostgreSQL only, as postgres://user:password@localhost:5432/name`
    )
  }
  const parameters = [...url.searchParams].map(
    ([name, value]) => [name.toLowerCase(), value] as const
  )
  if (parameters.some(([name]) => name === "service")) {
    throw new Error(
      "DATABASE_URL has the parameter service, which takes the server from pg_service.conf: name the local host in the URI itself"
    )
  }
  const hosts = parameters
    .filter(([name]) => HOST_PARAMETERS.has(name))
    .map(([name, value]) => ({ where: `its parameter ${name}`, host: value }))
  if (url.hostname !== "") {
    hosts.unshift({ where: "its host", host: authorityHost(url.hostname) })
  }
  if (hosts.length === 0) {
    throw new Error(
      "DATABASE_URL names no host, and backend3 serves no E2E run from such a URI: write the host into it, as postgres://user:password@localhost:5432/name, or name a socket directory with ?host=/run/postgresql"
    )
  }
  const refused = hosts.find(({ host }) => !isLocalHost(host))
  if (refused !== undefined) {
    throw new Error(
      `DATABASE_URL names a host that is not local in ${refused.where}: the E2E helpers write only a database on localhost, 127.0.0.1, ::1 or a Unix socket, as backend3 serves E2E runs only from one`
    )
  }
  // libpq would look for the `@` of a user part in the query of a URI
  // without a path.
  if (url.pathname === "") {
    url.pathname = "/"
  }
  url.hash = ""
  return url.href
}

/**
 * Runs a statement that changes exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @param tag - the command tag that `psql` prints for one changed row.
 * @param databaseUrl - the database to write.
 * @throws {Error} when `psql` is missing or the statement did not change one
 *   row.
 */
async function changeOneRow(
  sql: string,
  tag: "UPDATE 1" | "INSERT 0 1",
  databaseUrl: string
): Promise<void> {
  const { stdout } = await promisify(execFile)(
    "psql",
    [databaseUrl, "--no-psqlrc", "--command", sql],
    // Only the PATH: a PGHOSTADDR of the shell would win over the URL's host.
    { env: { PATH: process.env.PATH } }
  ).catch((cause: unknown) => {
    throw new Error(
      "psql could not write the E2E database: this test needs the PostgreSQL client and the database that backend3 serves, DATABASE_URL or the compose database on localhost:5432",
      { cause }
    )
  })
  if (stdout.trim() !== tag) {
    throw new Error(`not one row: ${stdout.trim()} of ${sql}`)
  }
}

/**
 * Runs an `UPDATE` of exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @param databaseUrl - the database to write; by default the run's
 *   ({@link e2eDatabaseUrl} of the process environment).
 * @throws {Error} when `DATABASE_URL` is refused, when `psql` is missing or
 *   when it did not update one row.
 */
export async function updateOneRow(
  sql: string,
  databaseUrl: string = e2eDatabaseUrl(process.env)
): Promise<void> {
  await changeOneRow(sql, "UPDATE 1", databaseUrl)
}

/**
 * Runs an `INSERT` of exactly one row.
 *
 * @param sql - the statement, from the test's own values only.
 * @param databaseUrl - the database to write; by default the run's
 *   ({@link e2eDatabaseUrl} of the process environment).
 * @throws {Error} when `DATABASE_URL` is refused, when `psql` is missing or
 *   when it did not insert one row.
 */
export async function insertOneRow(
  sql: string,
  databaseUrl: string = e2eDatabaseUrl(process.env)
): Promise<void> {
  await changeOneRow(sql, "INSERT 0 1", databaseUrl)
}
