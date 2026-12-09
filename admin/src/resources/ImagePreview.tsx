/**
 * An image of a record in its form, saved or newly chosen: what `ImageInput`
 * and `GalleryInput` show.
 */
import { useCallback } from "react"

import { cn } from "@/lib/utils"

/** Props of {@link ImagePreview}. */
export interface ImagePreviewProps {
  /** The image's address, or the chosen file. */
  readonly image: string | File
  /** Its alternative text. */
  readonly alt: string
  /** The classes of its size. */
  readonly className: string
}

/**
 * Renders the image.
 *
 * @param props - see {@link ImagePreviewProps}.
 * @returns the image, whole, scaled down to its size. A saved one is loaded
 *   only when it comes into view: a gallery can have more than a hundred, and
 *   the server has no smaller copies.
 */
export function ImagePreview({ image, alt, className }: ImagePreviewProps) {
  // A file has an address only while it is shown: it holds the file's memory
  // until it is revoked. The CSP allows `blob:` images.
  const showFile = useCallback(
    (element: HTMLImageElement | null) => {
      if (element === null || typeof image === "string") {
        return undefined
      }
      const address = URL.createObjectURL(image)
      element.src = address
      return () => URL.revokeObjectURL(address)
    },
    [image]
  )
  return (
    <img
      ref={showFile}
      // Before `src`: React sets them in this order, and `src` starts the load.
      loading="lazy"
      src={typeof image === "string" ? image : undefined}
      alt={alt}
      className={cn("max-w-full rounded-md border object-contain", className)}
    />
  )
}
