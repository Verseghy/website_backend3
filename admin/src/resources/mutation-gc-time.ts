/**
 * How long react-query keeps a request that a button sent, once nothing on
 * the page follows it: its screen or dialog is gone, or the button was
 * pressed again.
 *
 * Why not 0, which reads like "forget it at once": react-query forgets no
 * request that has no answer yet. When the time is over it looks whether the
 * answer is there, and otherwise waits for the same time again. With 0 that
 * is a timer that starts itself anew without a pause until the server
 * answers, however long that takes. (A query's `gcTime` of 0 is another
 * matter: a query that nothing shows is forgotten with its request.)
 *
 * Why not without a `gcTime`: react-query then keeps the answer for five
 * minutes. The lint rule `local/mutation-gc-time` fails a `useMutation` with
 * any other time, or none.
 *
 * And so an answer stays in the mutation cache for this long after its button
 * is gone. A request whose answer is a secret hands it to what shows it and
 * keeps it out of its result (`users/CredentialButtons.tsx`,
 * `posts/PostLink.tsx`).
 */

/** The `gcTime` of a button's `useMutation`, in milliseconds. */
export const MUTATION_GC_TIME = 1_000
