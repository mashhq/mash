import { read } from "./api";

/**
 * The home time zone Your month counts months, days and hours in, as the
 * machine's configuration names it; never the browser's, so every device
 * reads the same month.
 */
export const homeTimeZoneOptions = {
  queryKey: ["insights", "time-zone"],
  queryFn: async ({ signal }: { signal: AbortSignal }): Promise<string> =>
    (await read("/api/insights/time-zone", new URLSearchParams(), signal)).time_zone,
  staleTime: Infinity,
  // Read again only once settings have changed it (they invalidate it).
  refetchOnMount: true,
  retry: false,
} as const;
