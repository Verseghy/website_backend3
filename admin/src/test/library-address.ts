/**
 * The address of a media library file as the server spells it, for the tests
 * of what the editor links and shows: `library_file_url` of
 * `src/domain/storage_rules.rs`, which percent-encodes every byte of a
 * segment but the RFC 3986 unreserved characters. `encodeURIComponent` leaves
 * five more characters as they are.
 *
 * The admin itself never builds an address that goes into a body: it takes
 * the server's (`MediaEntryResponse.src`).
 */

/**
 * The server's address of a file.
 *
 * @param path - the file's path in the library, such as
 *   `uploads/Őszi félév/Meghívó #1.pdf`.
 * @returns the root-relative, percent-encoded address.
 */
export function libraryAddress(path: string): string {
  const segments = path
    .split("/")
    .map((segment) =>
      encodeURIComponent(segment).replace(
        /[!'()*]/g,
        (char) => `%${char.charCodeAt(0).toString(16).toUpperCase()}`
      )
    )
  return `/storage/${segments.join("/")}`
}
