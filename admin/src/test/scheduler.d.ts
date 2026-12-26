/**
 * What `finish-react-tasks.ts` uses of React's scheduler, the package that
 * react-dom brings and works with. It has no types of its own.
 */
declare module "scheduler" {
  /** The priority of what waits until nothing else is left. */
  export const unstable_IdlePriority: 5

  /**
   * Adds a task to the queue that react-dom's tasks are in.
   *
   * @param priority - when it is its turn.
   * @param callback - the task.
   */
  export function unstable_scheduleCallback(
    priority: typeof unstable_IdlePriority,
    callback: () => void
  ): unknown
}
