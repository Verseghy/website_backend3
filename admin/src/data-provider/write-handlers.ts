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
 * A record with an image of its own (`src/resources/ImageInput.tsx`) names
 * the member in `imageField`. A newly chosen file cannot go into the JSON
 * body, so the update uploads it first, to `<resource>/{id}/<imageField>`
 * (ADR 0015 §6), and then saves the other values with the address that the
 * upload answered, unless the upload already saved all there was to save.
 * The file goes first because it is the likeliest to be refused, and then
 * nothing is saved. When a text is refused after it, the image is saved
 * already, and the next save sends its address instead of the file.
 *
 * A create cannot send the file first, because the upload needs the record's
 * id. It saves the texts, then uploads (research: DECISIONS R47 (D205)). When
 * only the upload fails, the record exists, and the create rejects with
 * {@link SavedWithoutImageError}: the create page must not save again
 * (`src/resources/ResourceForms.tsx`).
 *
 * A record that may never be without its image (POS-H13: a post) has
 * `createsWithImage`, and its create sends both in one multipart request, the
 * DTO as the part `fields` and the file after it. So either both are saved or
 * nothing is, and every refusal is shown in the create form.
 *
 * Each handler sends through its context's `request`, so a save whose
 * session ended waits for the in-place sign-in and is sent again after it
 * (ADR 0006, "Follow-up work"). A refusal rejects with
 * {@link saveRefusalError}: one that names a member of the request is shown
 * at that input, any other as a notification. A network failure and an
 * answer that cannot be read reject with `ra.notification.http_error`, as
 * the reads do. ra-core gives a mutation no abort signal.
 */
import isEqual from "lodash/isEqual"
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
  type ApiRequestInit,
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
  /**
   * The same for an update, when its DTO has other members than the create's;
   * `toRequest` by default.
   */
  readonly toUpdateRequest?: WriteHandlersOptions<Row>["toRequest"]
  /**
   * The member of the record and of its update DTO that an `ImageInput`
   * edits, for example `image`, if the resource has one. The create's DTO
   * does not have it.
   */
  readonly imageField?: string & keyof Row
  /**
   * Whether the create sends the image of `imageField` together with its DTO,
   * because the server takes no new record without one. Off by default.
   */
  readonly createsWithImage?: boolean
}

/** The multipart part of an upload, which names the file's refusals too. */
const FILE_PART = "file"

/** The multipart part of a create with its image that holds the DTO. */
const FIELDS_PART = "fields"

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
 * The rejection of a create that saved the record but not its image. It has
 * the upload's message and status, so `authProvider.checkError` treats it as
 * the upload's own rejection. It never has a `body`, whose `errors` ra-core
 * would show in the create form.
 */
export class SavedWithoutImageError extends Error {
  /** The new record's id. */
  readonly id: number
  /** The HTTP status of a refused upload; none for any other failure. */
  readonly status: number | undefined
  /** Why the upload failed. */
  declare readonly cause: Error

  /**
   * @param id - the new record's id.
   * @param cause - the upload's rejection.
   */
  constructor(id: number, cause: Error) {
    super(cause.message, { cause })
    this.name = "SavedWithoutImageError"
    this.id = id
    this.status = cause instanceof HttpError ? cause.status : undefined
  }
}

/**
 * Builds the `create` and `update` handlers of one resource.
 *
 * A `create` whose image alone fails rejects with
 * {@link SavedWithoutImageError}.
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
  const {
    path,
    parseRow,
    toRequest,
    toUpdateRequest = toRequest,
    imageField,
    createsWithImage = false,
  } = options
  const problem = basePathProblem("path", path)
  if (problem !== undefined) {
    throw new DataProviderConfigError(problem)
  }

  /**
   * Sends one save and reads the saved record.
   *
   * @param context - the provider's context, whose `request` sends it.
   * @param target - the path below the API base path.
   * @param init - the method, the body and its content type.
   * @param refused - the rejection of a refused save, from its status and
   *   parsed body.
   * @param id - the record an update saves; a create has none yet.
   * @returns the saved record.
   * @throws {Error} with `ra.notification.http_error` on a network failure.
   * @throws {HttpError} from `refused` for a refused save.
   * @throws {UnreadableAnswerError} for an answer that is not a record,
   *   or is another record than `id`.
   */
  const send = async (
    context: DataProviderContext,
    target: string,
    init: ApiRequestInit,
    refused: (status: number, body: unknown) => HttpError,
    id?: number
  ): Promise<Row> => {
    let response: Response
    try {
      response = await context.request(target, init)
    } catch (error) {
      throw new Error(REFUSED_WITHOUT_ENVELOPE_KEY, { cause: error })
    }
    const body = await readJson(response)
    if (!response.ok) {
      throw refused(response.status, body)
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

  /**
   * Sends a request DTO, as {@link send} does.
   *
   * @param context - the provider's context.
   * @param method - `POST` for a create, `PUT` for an update.
   * @param target - the path below the API base path.
   * @param request - the DTO.
   * @param revert_of - the number of the loaded revision, if any.
   * @param id - the record an update saves.
   * @returns the saved record.
   */
  const save = (
    context: DataProviderContext,
    method: "POST" | "PUT",
    target: string,
    request: object,
    revert_of?: number,
    id?: number
  ): Promise<Row> => {
    const sent: UpdateRequest<object> =
      revert_of === undefined ? request : { ...request, revert_of }
    return send(
      context,
      target,
      {
        method,
        headers: {
          Accept: "application/json",
          "Content-Type": "application/json",
        },
        body: JSON.stringify(sent),
      },
      // Without `revert_of`, which has no input.
      (status, body) => saveRefusalError(status, body, request),
      id
    )
  }

  /**
   * Sends a record's new image, as {@link send} does. A refusal of the file,
   * and of a missing one, is shown at the image's input.
   *
   * @param context - the provider's context.
   * @param target - the path below the API base path.
   * @param field - the image's member.
   * @param file - the form's value of it; anything but a `File` is no image.
   * @param request - the new record's DTO, if the request creates it.
   * @param id - the record that gets the image; a new one has no id yet.
   * @returns the record with its new image saved.
   */
  const sendImage = (
    context: DataProviderContext,
    target: string,
    field: string,
    file: unknown,
    request?: object,
    id?: number
  ): Promise<Row> => {
    const body = new FormData()
    // First: the server refuses the fields before it reads the file.
    if (request !== undefined) {
      body.set(FIELDS_PART, JSON.stringify(request))
    }
    if (file instanceof File) {
      body.set(FILE_PART, file)
    }
    return send(
      context,
      target,
      // The browser writes the content type, with the boundary.
      { method: "POST", headers: { Accept: "application/json" }, body },
      (status, answer) => {
        const envelope = parseErrorEnvelope(answer)
        return saveRefusalError(
          status,
          envelope?.field === FILE_PART ? { ...envelope, field } : answer,
          { ...request, [field]: file }
        )
      },
      id
    )
  }

  /**
   * Uploads the new image of a saved record ({@link sendImage}).
   *
   * @param context - the provider's context.
   * @param id - the record.
   * @param field - the image's member.
   * @param file - the chosen file.
   * @returns the record with its new image saved.
   */
  const uploadImage = (
    context: DataProviderContext,
    id: number,
    field: string,
    file: File
  ): Promise<Row> =>
    sendImage(context, `${path}/${id}/${field}`, field, file, undefined, id)

  /** Where the server stored each uploaded file, and for which record. */
  const stored = new WeakMap<File, { id: number; address: unknown }>()

  return {
    async create(params, context) {
      const request = toRequest(params.data)
      const image =
        imageField === undefined ? undefined : params.data[imageField]
      if (imageField !== undefined && createsWithImage) {
        return {
          data: await sendImage(context, path, imageField, image, request),
        }
      }
      const created = await save(context, "POST", path, request)
      if (imageField === undefined || !(image instanceof File)) {
        return { data: created }
      }
      try {
        return {
          data: await uploadImage(context, created.id, imageField, image),
        }
      } catch (error) {
        throw new SavedWithoutImageError(created.id, error as Error)
      }
    },

    async update(params, context) {
      const id = recordId(params.id)
      if (id === undefined) {
        throw new HttpError(errorCodeKey("not_found"), 404, null)
      }
      let data: Readonly<Record<string, unknown>> = params.data
      const revertOf = loadedRevision(data)
      const image = imageField === undefined ? undefined : data[imageField]
      if (imageField !== undefined && image instanceof File) {
        const earlier = stored.get(image)
        if (earlier?.id === id) {
          // The form still holds the file after a save whose text was
          // refused. The record's revisions have its address by now.
          data = { ...data, [imageField]: earlier.address }
        } else {
          const saved = await uploadImage(context, id, imageField, image)
          const address = saved[imageField]
          stored.set(image, { id, address })
          data = { ...data, [imageField]: address }
          if (
            revertOf === undefined &&
            isEqual(
              toUpdateRequest(data),
              toUpdateRequest(saved as Readonly<Record<string, unknown>>)
            )
          ) {
            return { data: saved }
          }
        }
      }
      const request = toUpdateRequest(data)
      return {
        data: await save(
          context,
          "PUT",
          `${path}/${id}`,
          request,
          revertOf,
          id
        ),
      }
    },
  }
}
