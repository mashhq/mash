import { queryOptions } from "@tanstack/svelte-query";
import { type Catalog, catalog } from "./api";
import type { Scope } from "./scope.svelte";

export const catalogOptions = queryOptions({
  queryKey: ["catalog"],
  queryFn: ({ signal }) => catalog(signal),
  staleTime: Infinity,
  retry: false,
  refetchOnMount: false,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
});
export function searchQueryKey(params: string): readonly ["search", string] {
  return ["search", params];
}

/** Submitted searches and reading pages change only at the reader's request. */
export const stableRead = {
  // Explicit reads must settle even when navigator.onLine is false. Otherwise
  // TanStack pauses them before fetch and the screen stays "Loading" forever.
  networkMode: "always",
  staleTime: Infinity,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
  refetchOnMount: false,
  retry: false,
  refetchInterval: false,
} as const;

/** The catalogue a scoped page lists, with the scope it ended up showing. */
export interface Scoped extends Catalog {
  readonly scope: Scope;
}
