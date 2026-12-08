/**
 * The generic write handlers of an admin resource: ra-core's `create` and
 * `update` over the shared admin write contract (recipe 12 of the project
 * skill; parity SHR-10, SHR-13, SHR-18; ADR 0021 §4).
 *
 * Why it exists: every admin resource is saved the same way. A create is
 * `POST /api/admin/<resource>`, an update `PUT /api/admin/<resource>/{id}`,
 * both with the resource's request DTO as a JSON object, and both answer
 * the saved record. So a slice registers a resource's saves with one call,
 * {@link createWriteHandlers}, beside its `createListHandlers`, and writes
 * only `toRequest`, which picks the DTO's members from the form's values:
 * the server refuses a body with any other member (`422 invalid_body`), and
 * ra-core's `data` is the whole record, its `id` included. An update whose
 * form holds a loaded revision (`./loaded-revision.ts`) also sends its number
 * as `revert_of`, which every update takes beside its DTO (ADR 0011 §4).
 *
 * Each handler sends through its context's `request`, so a save whose
 * session ended waits for the in-place sign-in and is sent again after it
 * (ADR 0006, "Follow-up work"). A refusal rejects with
 * {@link saveRefusalError}: one that names a member of the request is shown
 * at that input, any other as a notification. A network failure and an
 * answer that cannot be read reject with `ra.notification.http_error`, as
 * the reads do. ra-core gives a mutation no abort signal.
 */
import { HttpError } from "ra-core"

import { basePathProblem } from "@/api/base-path"
import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  envelopeMessage,
  errorCodeKey,
  parseErrorEnvelope,
  refusalError,
} from "@/api/error-envelope"
import type { UpdateRequest } from "@/bindings/UpdateRequest"

import {
  DataProviderConfigError,
  type DataProviderContext,
  type ResourceHandlers,
} from "./data-provider"
import { recordId } from "./list-contract"
import { UnreadableAnswerError, readJson, type ListRow } from "./list-handlers"
import { loadedRevision } from "./loaded-revision"

/** Options of {@link createWriteHandlers}. */
export interface WriteHandlersOptions<Row extends ListRow> {
  /**
   * The resource's path below the admin API, for example `/labels`, as
   * `createListHandlers` takes it.
   */
  readonly path: string
  /** Reads the saved record of an answer, as `createListHandlers` does. */
  readonly parseRow: (value: unknown) => Row | undefined
  /**
   * Builds the request DTO from a form's values: exactly the DTO's members,
   * each in the type the DTO declares. An emptied input is `null` in
   * ra-core's values; a required text sends `""` for it, which the server
   * refuses at the field, where `null` would be an `invalid_body`.
   *
   * Every member needs an input in the resource's form, because a refusal
   * that names the member is shown there and nowhere else.
   */
  readonly toRequest: (data: Readonly<Record<string, unknown>>) => object
}

/**
 * The prefix of an ra-core form error that carries a message key with its
 * values. ra-core's `useInput` writes its validators' errors in this form
 * and its `<ValidationError>` translates them; a plain string error would
 * leave the placeholders of `errors.<code>` unfilled. ra-core does not
 * export it, so a test renders an error of {@link saveRefusalError} through
 * ra-core's own component.
 */
const RA_CORE_MESSAGE_PREFIX = "@@react-admin@@"

/**
 * The rejection of a refused save.
 *
 * When the envelope's `field` is a member of `request`, the error's `body`
 * gets ra-core's `errors` (`{ [field]: message }`): ra-core's form then
 * shows the Hungarian message, filled with the envelope's `params`, at that
 * input, and `ra.message.invalid_form` as the notification. Any other
 * refusal stays `refusalError`'s, which the pages of
 * `src/resources/ResourceForms.tsx` show as a notification. A field outside the request has no input: react-hook-form
 * would show its error nowhere, and keep it, refusing every later save.
 *
 * @param status - the HTTP status of the answer, `4xx` or `5xx`.
 * @param body - the parsed JSON body, or `undefined` when it was not JSON.
 * @param request - the request DTO that was sent.
 * @returns the rejection, whose status `authProvider.checkError` reads.
 */
export function saveRefusalError(
  status: number,
  body: unknown,
  request: object
): HttpError {
  const error = refusalError(status, body)
  const envelope = parseErrorEnvelope(body)
  if (
    envelope === undefined ||
    envelope.field === null ||
    !Object.hasOwn(request, envelope.field)
  ) {
    return error
  }
  const message = envelopeMessage(envelope)
  const formError =
    message.kind === "key"
      ? { message: message.key, args: message.values }
      : { message: message.text, args: {} }
  return new HttpError(error.message, status, {
    ...envelope,
    errors: {
      [envelope.field]: `${RA_CORE_MESSAGE_PREFIX}${JSON.stringify(formError)}`,
    },
  })
}

/**
 * Builds the `create` and `update` handlers of one resource.
 *
 * An `update` whose id cannot name a record (`recordId`) rejects with the
 * Hungarian `not_found` message and status `404`, as `getOne` does, without
 * a request.
 *
 * @param options - see {@link WriteHandlersOptions}.
 * @returns the two handlers, to be spread beside the resource's list
 *   handlers.
 * @throws {DataProviderConfigError} when `path` is not a root-relative
 *   path.
 */
export function createWriteHandlers<Row extends ListRow>(
  options: WriteHandlersOptions<Row>
): Required<Pick<ResourceHandlers, "create" | "update">> {
  const { path, parseRow, toRequest } = options
  const problem = basePathProblem("path", path)
  if (problem !== undefined) {
    throw new DataProviderConfigError(problem)
  }

  /**
   * Sends one save and reads the saved record.
   *
   * @param context - the provider's context, whose `request` sends it.
   * @param method - `POST` for a create, `PUT` for an update.
   * @param target - the path below the API base path.
   * @param data - the form's values.
   * @param id - the record an update saves; a create has none yet.
   * @returns the saved record.
   * @throws {Error} with `ra.notification.http_error` on a network failure.
   * @throws {HttpError} from {@link saveRefusalError} for a refused save.
   * @throws {UnreadableAnswerError} for an answer that is not a record,
   *   or is another record than `id`.
   */
  const save = async (
    context: DataProviderContext,
    method: "POST" | "PUT",
    target: string,
    data: Readonly<Record<string, unknown>>,
    id?: number
  ): Promise<Row> => {
    const request = toRequest(data)
    // A create form never holds one.
    const revert_of = loadedRevision(data)
    const sent: UpdateRequest<object> =
      revert_of === undefined ? request : { ...request, revert_of }
    let response: Response
    try {
      response = await context.request(target, {
        method,
        headers: {
          Accept: "application/json",
          "Content-Type": "application/json",
        },
        body: JSON.stringify(sent),
      })
    } catch (error) {
      throw new Error(REFUSED_WITHOUT_ENVELOPE_KEY, { cause: error })
    }
    const body = await readJson(response)
    if (!response.ok) {
      // Without `revert_of`, which has no input.
      throw saveRefusalError(response.status, body, request)
    }
    const record = parseRow(body)
    if (record === undefined || (id !== undefined && record.id !== id)) {
      throw new UnreadableAnswerError(
        `${context.apiBaseUrl}${target}`,
        response.status
      )
    }
    return record
  }

  return {
    async create(params, context) {
      return { data: await save(context, "POST", path, params.data) }
    },

    async update(params, context) {
      const id = recordId(params.id)
      if (id === undefined) {
        throw new HttpError(errorCodeKey("not_found"), 404, null)
      }
      return {
        data: await save(context, "PUT", `${path}/${id}`, params.data, id),
      }
    },
  }
}
