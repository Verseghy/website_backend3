/**
 * Who did something to a record, as the history panel and the trash show it
 * (ADR 0011 §8): an account by its name, also once it is no longer in use
 * (ADR 0006 §7).
 */
import type { ActorResponse } from "@/bindings/ActorResponse"
import { Badge } from "@/components/ui/badge"
import { useT } from "@/i18n/keys"

/**
 * An actor's name.
 *
 * @param props.actor - who acted.
 * @returns an account's name, marked when the account is no longer in use, or
 *   what acted without one.
 */
export function ActorName({ actor }: { readonly actor: ActorResponse }) {
  const t = useT()
  if (actor.kind !== "user") {
    return t(`history.actor.${actor.kind}`)
  }
  return (
    <>
      {actor.name}
      {actor.active ? null : (
        <Badge variant="secondary" className="ml-2">
          {t("history.actor.inactive")}
        </Badge>
      )}
    </>
  )
}
