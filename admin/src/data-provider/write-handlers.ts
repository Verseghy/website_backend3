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
 * A record with a list of images (`src/resources/GalleryInput.tsx`) names the
 * member in `galleryField`. Its new files are uploaded after the record's own
 * image, to `<resource>/{id}/<galleryField>`: one request for each, in the
 * list's order, which is the order in which the server adds them. A refused
 * file does not stop the others, so one save tells about all of them, each at
 * its place. After any other failure, such as a lost network, nothing more is
 * sent. An update then has not saved the texts, and the next one sends only
 * the files that are missing. A create uploads the list after the record.
 *
 * Each upload is a save of its own on the server, so a save that fails after
 * one has not been undone. Every stored file is noted in `./stored-files.ts`:
 * the next save of the record sends its address instead of the file, and the
 * image inputs say that it is saved already.
 *
 * An update states the version of the record that the form's values are based
 * on, and the record's answers carry their own (ADR 0064): the form hands its
 * {@link SaveBasis} over in the save's data, and every request of the save,
 * each upload and the texts, is based on what the one before it stored
 * (`./stale-save.ts`). An upload sends the version as its first part,
 * `fields`, a `VersionRequest`; the texts send it beside the DTO, as
 * `version`, with `overwrite: true` when the editor chose to save over a
 * newer version. The uploads of a new record are based on the version that
 * its create answered.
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
import type { VersionRequest } from "@/bindings/VersionRequest"

import {
  DataProviderConfigError,
  type ApiRequestInit,
  type DataProviderContext,
  type ResourceHandlers,
} from "./data-provider"
import { recordId } from "./list-contract"
import { UnreadableAnswerError, readJson, type ListRow } from "./list-handlers"
import { loadedRevision } from "./loaded-revision"
import {
  SaveSteps,
  isVersion,
  readSaveBasis,
  type SaveBasis,
} from "./stale-save"
import { noteStoredFile, storedFile } from "./stored-files"

/**
 * A record that a form edits: its answers carry the version that an update
 * sends back (ADR 0064).
 */
export interface VersionedRow extends ListRow {
  /** The record's version, its `updated_at` as the server wrote it. */
  readonly version: string
}

/** Options of {@link createWriteHandlers}. */
export interface WriteHandlersOptions<Row extends VersionedRow> {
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
   * The path of one record below the admin API, which an update is sent to:
   * `<path>/<id>` by default. A resource of one record that has no id in
   * its routes names its own path (the site settings: `PUT
   * /api/admin/site-settings`).
   */
  readonly recordPath?: (id: number) => string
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
  /**
   * The member of the record and of its update DTO that a `GalleryInput`
   * edits, a list of addresses, if the resource has one. The create's DTO does
   * not have it.
   */
  readonly galleryField?: string & keyof Row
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
 * Reads a form error as {@link saveRefusalError} writes it, for a place that
 * shows it without ra-core's `<ValidationError>`.
 *
 * @param error - the error of an input.
 * @returns the message and its values. The message of an unknown code, and a
 *   plain error, are texts and no keys: translate them with themselves as the
 *   default.
 */
export function readFormError(error: string): {
  readonly message: string
  readonly args: Readonly<Record<string, string | number>>
} {
  return error.startsWith(RA_CORE_MESSAGE_PREFIX)
    ? (JSON.parse(error.slice(RA_CORE_MESSAGE_PREFIX.length)) as ReturnType<
        typeof readFormError
      >)
    : { message: error, args: {} }
}

/**
 * A list index in a field's path, as the server writes it: no sign and no
 * leading zero.
 */
const LIST_INDEX = /^(?:0|[1-9][0-9]*)$/

/**
 * Whether an error envelope's `field` names a value of the request that was
 * sent: one of its own members, or, by the path that the server writes for
 * one item of a list (ADR 0021 §4), a member of that item, such as
 * `phones.0.number` for the number of the first phone.
 *
 * @param request - the request DTO that was sent.
 * @param field - the envelope's `field`.
 * @returns `true` when each dot-separated step of `field` is an own member
 *   of the object before it, or an index of the list before it; `false` for
 *   anything else, an inherited member's name (`toString`) or an empty step
 *   included.
 */
function namesRequestValue(request: object, field: string): boolean {
  let value: unknown = request
  for (const step of field.split(".")) {
    if (Array.isArray(value)) {
      if (!LIST_INDEX.test(step) || Number(step) >= value.length) {
        return false
      }
      value = value[Number(step)]
    } else if (
      typeof value === "object" &&
      value !== null &&
      Object.hasOwn(value, step)
    ) {
      value = (value as Record<string, unknown>)[step]
    } else {
      return false
    }
  }
  return true
}

/**
 * The rejection of a refused save.
 *
 * When the envelope's `field` names a value of `request` ({@link
 * namesRequestValue}), the error's `body` gets ra-core's `errors`
 * (`{ [field]: message }`): ra-core's form then shows the Hungarian message,
 * filled with the envelope's `params`, at that input, and
 * `ra.message.invalid_form` as the notification. ra-core hands the key to
 * react-hook-form's `setError`, which reads a path such as `phones.0.number`
 * as the input of that item of the list. Any other refusal stays
 * `refusalError`'s, which the pages of `src/resources/ResourceForms.tsx` show
 * as a notification. A field outside the request has no input:
 * react-hook-form would show its error nowhere, and keep it, refusing every
 * later save.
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
    !namesRequestValue(request, envelope.field)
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
 * The rejection of a create that saved the record but not its images. It has
 * the upload's message and status, so `authProvider.checkError` treats it as
 * the upload's own rejection. It never has a `body`, whose `errors` ra-core
 * would show in the create form.
 */
export class SavedWithoutImageError extends Error {
  /** The new record's id. */
  readonly id: number
  /** The HTTP status of a refused upload; none for any other failure. */
  readonly status: number | undefined
  /**
   * The names of the files that were not uploaded. Empty for a resource
   * without a `galleryField`, which has only its one image.
   */
  readonly missing: readonly string[]
  /** Why the upload failed. */
  declare readonly cause: Error

  /**
   * @param id - the new record's id.
   * @param cause - the upload's rejection.
   * @param missing - see {@link missing}.
   */
  constructor(id: number, cause: Error, missing: readonly string[] = []) {
    super(cause.message, { cause })
    this.name = "SavedWithoutImageError"
    this.id = id
    this.status = cause instanceof HttpError ? cause.status : undefined
    this.missing = missing
  }
}

/**
 * What an update is based on (ADR 0064).
 *
 * @param data - the values that the update sends: the form hands its
 *   {@link SaveBasis} over in them (`withSaveBasis` of `./stale-save.ts`),
 *   and they hold the version of the record that they were read with, which
 *   is the basis of a caller without a form.
 * @returns the form's basis, or else the version of `data`, which does not
 *   overwrite.
 * @throws {TypeError} when `data` names no version: the server would refuse
 *   the update as `invalid_body`.
 */
export function updateBasis(
  data: Readonly<Record<string, unknown>>
): SaveBasis {
  const basis = readSaveBasis(data)
  if (basis !== undefined) {
    return basis
  }
  const { version } = data
  if (!isVersion(version)) {
    throw new TypeError(
      "an update states the version of the record that it is based on (ADR 0064): pass a SaveBasis with its data, or read the record first"
    )
  }
  return { version, overwrite: false }
}

/**
 * Builds the `create` and `update` handlers of one resource.
 *
 * A `create` whose uploads alone fail rejects with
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
export function createWriteHandlers<Row extends VersionedRow>(
  options: WriteHandlersOptions<Row>
): Required<Pick<ResourceHandlers, "create" | "update">> {
  const {
    path,
    parseRow,
    toRequest,
    toUpdateRequest = toRequest,
    recordPath = (id: number) => `${path}/${id}`,
    imageField,
    createsWithImage = false,
    galleryField,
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
   * @param update - for an update: the record, the steps of its save, which
   *   give the version that it is based on, and the number of the loaded
   *   revision, if any. A create has none.
   * @returns the saved record.
   */
  const save = async (
    context: DataProviderContext,
    method: "POST" | "PUT",
    target: string,
    request: object,
    update?: {
      readonly id: number
      readonly steps: SaveSteps
      readonly revert_of: number | undefined
    }
  ): Promise<Row> => {
    let sent: object = request
    let basis: VersionRequest | undefined
    if (update !== undefined) {
      basis = update.steps.next()
      const { revert_of } = update
      sent = {
        ...request,
        ...basis,
        ...(revert_of !== undefined && { revert_of }),
      } satisfies UpdateRequest<object>
    }
    const saved = await send(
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
      // Without `revert_of` and the version, which have no input.
      (status, body) => saveRefusalError(status, body, request),
      update?.id
    )
    if (update !== undefined && basis !== undefined) {
      update.steps.stored(basis, saved.version)
    }
    return saved
  }

  /**
   * Sends a record's new image, as {@link send} does. A refusal of the file,
   * and of a missing one, is shown at the image's input.
   *
   * @param context - the provider's context.
   * @param target - the path below the API base path.
   * @param field - the image's member.
   * @param file - the form's value of it; anything but a `File` is no image.
   * @param fields - the first part, `fields`: the new record's DTO when the
   *   request creates it, otherwise the version that the upload is based on.
   * @param id - the record that gets the image; a new one has no id yet.
   * @returns the record with its new image saved.
   */
  const sendImage = (
    context: DataProviderContext,
    target: string,
    field: string,
    file: unknown,
    fields: object,
    id?: number
  ): Promise<Row> => {
    const body = new FormData()
    // First: the server refuses the fields before it reads the file.
    body.set(FIELDS_PART, JSON.stringify(fields))
    // A refusal of a member of a create's DTO is shown at its input; the
    // version has none.
    const request = id === undefined ? fields : {}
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
   * The address of a file that an earlier save stored for a record of this
   * resource (`./stored-files.ts`).
   *
   * @param file - the chosen file.
   * @param id - the record.
   * @returns the `address`, or `undefined` when no save stored the file for
   *   that record.
   */
  const earlierUpload = (
    file: File,
    id: number
  ): { readonly address: unknown } | undefined => {
    const earlier = storedFile(file)
    return earlier?.path === path && earlier.id === id ? earlier : undefined
  }

  /**
   * Uploads a new file of a saved record ({@link sendImage}), unless an
   * earlier save did: the form still holds the file after a save that was
   * refused later on. The record's revisions have its address by then. A
   * stored file is noted for the inputs, which say that it is saved.
   *
   * @param context - the provider's context.
   * @param id - the record.
   * @param field - the member that gets the file's address, or a list of
   *   addresses, to whose end the server adds it.
   * @param file - the chosen file.
   * @param steps - the steps of the save, which give the version that the
   *   upload is based on.
   * @returns the file's `address`, and the record as the upload `saved` it,
   *   if there was one.
   */
  const storeFile = async (
    context: DataProviderContext,
    id: number,
    field: string & keyof Row,
    file: File,
    steps: SaveSteps
  ): Promise<{ readonly address: unknown; readonly saved?: Row }> => {
    const earlier = earlierUpload(file, id)
    if (earlier !== undefined) {
      return { address: earlier.address }
    }
    const target = `${path}/${id}/${field}`
    const basis = steps.next()
    const saved = await sendImage(context, target, field, file, basis, id)
    steps.stored(basis, saved.version)
    const value: unknown = saved[field]
    const address: unknown = Array.isArray(value) ? value.at(-1) : value
    noteStoredFile(file, { path, id, address })
    return { address, saved }
  }

  /**
   * Uploads the new files in a form's list of images, one by one.
   *
   * @param context - the provider's context.
   * @param id - the record.
   * @param field - the list's member.
   * @param items - the list: addresses and files.
   * @param steps - the steps of the save.
   * @returns the `addresses` in the list's order, and the record as the last
   *   upload `saved` it, if there was one.
   * @throws {HttpError} once every file was sent, when the server refused
   *   some: ra-core's `errors` have the message of each at its place in the
   *   list.
   * @throws {Error} the first failure that is not about its file, at once.
   */
  const storeGallery = async (
    context: DataProviderContext,
    id: number,
    field: string & keyof Row,
    items: readonly unknown[],
    steps: SaveSteps
  ): Promise<{
    readonly addresses: readonly unknown[]
    readonly saved?: Row
  }> => {
    const addresses: unknown[] = []
    const refusals: Record<number, unknown> = {}
    let refused: HttpError | undefined
    let saved: Row | undefined
    for (const [index, item] of items.entries()) {
      if (!(item instanceof File)) {
        addresses.push(item)
        continue
      }
      try {
        const file = await storeFile(context, id, field, item, steps)
        addresses.push(file.address)
        saved = file.saved ?? saved
      } catch (error) {
        // Anything but a refusal of the file, such as a newer version of the
        // record, stops the save at once.
        if (!(error instanceof HttpError) || error.body?.errors === undefined) {
          throw error
        }
        refusals[index] = error.body.errors[field]
        refused ??= error
      }
    }
    if (refused !== undefined) {
      throw new HttpError(refused.message, refused.status, {
        ...refused.body,
        errors: { [field]: refusals },
      })
    }
    return { addresses, saved }
  }

  /**
   * Uploads every new file in a form's values: the record's own image, then
   * the list of images.
   *
   * @param context - the provider's context.
   * @param id - the record.
   * @param data - the form's values.
   * @param steps - the steps of the save.
   * @returns the `values` with the files' addresses in their places, and the
   *   record as the last upload `saved` it, if there was one.
   */
  const storeFiles = async (
    context: DataProviderContext,
    id: number,
    data: Readonly<Record<string, unknown>>,
    steps: SaveSteps
  ): Promise<{
    readonly values: Readonly<Record<string, unknown>>
    readonly saved?: Row
  }> => {
    let values = data
    let saved: Row | undefined
    const image = imageField === undefined ? undefined : data[imageField]
    if (imageField !== undefined && image instanceof File) {
      const file = await storeFile(context, id, imageField, image, steps)
      values = { ...values, [imageField]: file.address }
      saved = file.saved
    }
    const items = galleryField === undefined ? undefined : data[galleryField]
    if (galleryField !== undefined && Array.isArray(items)) {
      const gallery = await storeGallery(
        context,
        id,
        galleryField,
        items,
        steps
      )
      values = { ...values, [galleryField]: gallery.addresses }
      saved = gallery.saved ?? saved
    }
    return { values, saved }
  }

  /**
   * The names of a new record's files that were not uploaded.
   *
   * @param id - the record.
   * @param data - the form's values.
   * @returns see {@link SavedWithoutImageError.missing}.
   */
  const missingFiles = (
    id: number,
    data: Readonly<Record<string, unknown>>
  ): string[] =>
    galleryField === undefined
      ? []
      : [imageField === undefined ? undefined : data[imageField]]
          .concat(data[galleryField])
          .filter((item) => item instanceof File)
          .filter((file) => earlierUpload(file, id) === undefined)
          .map((file) => file.name)

  return {
    async create({ data }, context) {
      const request = toRequest(data)
      let created: Row
      if (imageField !== undefined && createsWithImage) {
        const image: unknown = data[imageField]
        created = await sendImage(context, path, imageField, image, request)
        if (image instanceof File) {
          const address: unknown = created[imageField]
          noteStoredFile(image, { path, id: created.id, address })
        }
      } else {
        created = await save(context, "POST", path, request)
      }
      // The uploads are based on the version that the create answered.
      const steps = new SaveSteps(path, created.id, {
        version: created.version,
        overwrite: false,
      })
      try {
        const { saved } = await storeFiles(context, created.id, data, steps)
        return { data: saved ?? created }
      } catch (error) {
        throw new SavedWithoutImageError(
          created.id,
          error as Error,
          missingFiles(created.id, data)
        )
      }
    },

    async update(params, context) {
      const id = recordId(params.id)
      if (id === undefined) {
        throw new HttpError(errorCodeKey("not_found"), 404, null)
      }
      const steps = new SaveSteps(path, id, updateBasis(params.data))
      const revertOf = loadedRevision(params.data)
      const { values, saved } = await storeFiles(
        context,
        id,
        params.data,
        steps
      )
      const request = toUpdateRequest(values)
      if (
        saved !== undefined &&
        revertOf === undefined &&
        isEqual(
          request,
          toUpdateRequest(saved as Readonly<Record<string, unknown>>)
        )
      ) {
        return { data: saved }
      }
      return {
        data: await save(context, "PUT", recordPath(id), request, {
          id,
          steps,
          revert_of: revertOf,
        }),
      }
    },
  }
}
