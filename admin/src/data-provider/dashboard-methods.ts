/**
 * The data provider's method for the dashboard, „Irányítópult” (ADR 0019 §6;
 * parity NEW-12): its name and type. ra-core has no method for it, so it is
 * backend3's own; it is apart from its handler
 * (`src/dashboard/dashboard-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists it.
 */
import type { DashboardResponse } from "@/bindings/DashboardResponse"

/** The names of the methods. */
export const DASHBOARD_METHODS = ["getDashboard"] as const

/** What {@link DashboardMethods.getDashboard} takes. */
export interface DashboardParams {
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every read of the provider does. */
export interface DashboardMethods {
  /**
   * The sections of the dashboard that the signed-in account may see. The
   * server decides which: a section that the account may not see is absent
   * from the answer. Its figures may be a few minutes old. Writes nothing.
   */
  getDashboard: (
    resource: string,
    params: DashboardParams
  ) => Promise<{ data: DashboardResponse }>
}
