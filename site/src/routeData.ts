import { defineRouteMiddleware } from "@astrojs/starlight/route-data";
import { tagline } from "./brand.ts";

type Route = App.Locals["starlightRoute"];

export const onRequest = defineRouteMiddleware((context) => {
  const route = context.locals.starlightRoute;
  if (route.entry.data.template === "splash" && route.entry.data.hero) brandLanding(route);
  if (isGuidesDirectory(route)) route.hasSidebar = true;
});

// The guides directory is a splash page, so Starlight leaves the sidebar out
// of it. It is still a docs page, and on a phone the sidebar is the docs'
// menu, so the page gets Starlight's own sidebar back: the same groups and
// controls every guide shows. Sidebar.astro keeps it off wide screens, where
// the directory's cards take the full width.
function isGuidesDirectory(route: Route): boolean {
  return route.entry.data.template === "splash" && route.id.split("/").at(-1) === "guides";
}

// The landing page's title and link previews carry the tagline: the title is
// "Ragabond: Supercharged context for your agents." and a shared link shows the
// tagline under it. The page's own description, the longer paragraph under
// the headline, stays the search engines' description.
function brandLanding(route: Route): void {
  const title = `Ragabond: ${tagline}`;
  for (const entry of route.head) {
    if (entry.tag === "title") entry.content = title;
    const key = entry.attrs?.property ?? entry.attrs?.name;
    if (key === "og:title" || key === "twitter:title")
      entry.attrs = { ...entry.attrs, content: title };
    if (key === "og:description" || key === "twitter:description")
      entry.attrs = { ...entry.attrs, content: tagline };
  }
}
