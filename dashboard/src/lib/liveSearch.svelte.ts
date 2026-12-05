// Debounced server search shared by the top bar and desktop quick panel.
import { createQuery } from "@tanstack/svelte-query";
import { search } from "./api";
import type { Scoped } from "./queries";
import { parseApplied } from "./search";
import type { SearchHit } from "./types";

export interface LiveSearchOptions {
  readonly typed: string;
  readonly enabled: boolean;
  readonly catalogue: Scoped | undefined;
  readonly withoutCatalogue?: boolean;
  readonly limit: number;
}

export interface LiveSearch {
  readonly hits: readonly SearchHit[];
  readonly status: { readonly text: string; readonly retry: boolean };
  readonly error: Error | null;
  readonly answered: boolean;
  retry(): void;
}

export function createLiveSearch(options: () => LiveSearchOptions): LiveSearch {
  let paused = $state("");
  $effect(() => {
    const value = options().typed;
    const timer = setTimeout(() => (paused = value), 200);
    return () => clearTimeout(timer);
  });
  const result = createQuery(() => {
    const { enabled, catalogue, withoutCatalogue, limit } = options();
    const machines = catalogue?.scope.kind === "node" ? [catalogue.scope.node] : [];
    const applied = { ...parseApplied(""), query: paused, machines };
    return {
      queryKey: ["live-search", paused, machines, limit],
      queryFn: ({ signal }: { signal: AbortSignal }) =>
        search(applied, catalogue?.localNode ?? "", signal, limit),
      enabled: enabled && paused.length >= 2 && (!!catalogue || withoutCatalogue === true),
      networkMode: "always" as const,
      staleTime: 30_000,
      retry: false,
      refetchOnWindowFocus: false,
    };
  });
  return {
    get hits() {
      return (result.data?.hits ?? []).slice(0, options().limit);
    },
    get status() {
      if (result.error) return { text: result.error.message, retry: true };
      return { text: result.isFetching ? "Searching…" : "", retry: false };
    },
    get error() {
      return result.error;
    },
    get answered() {
      return result.data !== undefined || result.error !== null;
    },
    retry: () => {
      void result.refetch();
    },
  };
}
