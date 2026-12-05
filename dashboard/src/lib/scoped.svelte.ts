// Every page filters the same server catalogue. Connection failures stay visible.
import { createQuery } from "@tanstack/svelte-query";
import { catalogOptions, type Scoped } from "./queries";
import { scope, scopeCatalog } from "./scope.svelte";

/** What a page needs of the scoped catalogue; it reads like a query. */
export interface ScopedQuery {
  readonly data: Scoped | undefined;
  readonly error: Error | null;
  readonly isError: boolean;
  readonly isPending: boolean;
  readonly isFetching: boolean;
  readonly dataUpdatedAt: number;
  refetch: () => unknown;
}

/** Call while a component starts, like `createQuery`. */
export function createScoped(): ScopedQuery {
  const whole = createQuery(() => catalogOptions);
  const data = $derived.by((): Scoped | undefined => {
    if (!whole.data) return undefined;
    const target = scope.resolve(whole.data.localNode);
    if (!target) return undefined;
    return { ...scopeCatalog(whole.data, target), scope: target };
  });
  return {
    get data() {
      return data;
    },
    get error() {
      return whole.error;
    },
    get isError() {
      return whole.isError;
    },
    get isPending() {
      return !whole.isError && data === undefined;
    },
    get isFetching() {
      return whole.isFetching;
    },
    get dataUpdatedAt() {
      return whole.dataUpdatedAt;
    },
    refetch: () => whole.refetch(),
  };
}
