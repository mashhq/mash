import { expect, type Page, test } from "@playwright/test";

async function followSidebar(page: Page, path: string): Promise<void> {
  const link = page.locator(`nav.sidebar a[href="${path}"]`);
  for (const section of await link.locator("xpath=ancestor::details").all()) {
    if ((await section.getAttribute("open")) === null)
      await section.locator(":scope > summary").click();
  }
  await link.click();
}

const locales = [
  {
    path: "es",
    lang: "es",
    label: "Español",
    docs: "Documentación",
    search: "Buscar",
    fallback: "Esta página aún no está disponible en tu idioma.",
  },
  {
    path: "fr",
    lang: "fr",
    label: "Français",
    docs: "Documentation",
    search: "Rechercher",
    fallback: "Ce contenu n’est pas encore disponible dans votre langue.",
  },
  {
    path: "zh-cn",
    lang: "zh-CN",
    label: "简体中文",
    docs: "文档",
    search: "搜索",
    fallback: "此内容尚不支持你的语言。",
  },
  {
    path: "ja",
    lang: "ja",
    label: "日本語",
    docs: "ドキュメント",
    search: "検索",
    fallback: "このコンテンツはまだ日本語訳がありません。",
  },
];

for (const locale of locales) {
  test(`${locale.label} readers get current setup at their existing URLs`, async ({ page }) => {
    await page.goto("/quick-start/");
    await page
      .getByRole("combobox", { name: "Select language" })
      .selectOption({ label: locale.label });
    await expect(page).toHaveURL(`/${locale.path}/quick-start/`);
    await expect(page.locator("html")).toHaveAttribute("lang", locale.lang);
    await expect(page.locator("main")).toHaveAttribute("lang", "en");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Quick start");
    await expect(page.getByText(locale.fallback, { exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Start the Mash service" })).toBeVisible();

    await followSidebar(page, `/${locale.path}/installation/`);
    await expect(page).toHaveURL(`/${locale.path}/installation/`);
    const guide = page.locator(".sl-markdown-content");
    await expect(guide).toContainText("mash services start");
    await expect(guide.getByRole("heading", { name: "Set up in your browser" })).toBeVisible();
    await guide.getByRole("link", { name: "See the dashboard setup steps" }).click();
    await expect(page).toHaveURL("/dashboard/#set-up-mash-from-the-dashboard");
    await expect(page.locator("#set-up-mash-from-the-dashboard")).toBeAttached();
  });

  test(`${locale.label} service and history bookmarks use current English guides`, async ({
    page,
  }) => {
    for (const [route, text] of [
      ["local-search", "docker compose logs mash"],
      ["shared-index", "PostgreSQL"],
      ["backup", "mash export"],
      ["uninstall", "mash uninstall --yes"],
    ]) {
      const response = await page.goto(`/${locale.path}/${route}/`);
      expect(response?.status()).toBe(200);
      await expect(page.locator("main")).toHaveAttribute("lang", "en");
      await expect(page.getByText(locale.fallback, { exact: true })).toBeVisible();
      await expect(page.locator(".sl-markdown-content")).toContainText(text);
      await expect(page.locator("main[data-pagefind-body]")).toHaveCount(0);
    }
    await expect(page.locator(".sl-markdown-content")).not.toContainText("--keep-history");
  });

  test(`${locale.label} navigation retains locale and indexes reviewed translations`, async ({
    page,
  }) => {
    await page.goto(`/${locale.path}/guides/`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Mash documentation");
    await expect(
      page.locator("header").getByRole("link", { name: locale.docs, exact: true }),
    ).toHaveAttribute("href", `/${locale.path}/guides/`);
    await page.locator('.sl-markdown-content a[href="/search-languages/"]').click();
    await page
      .getByRole("combobox", { name: "Select language" })
      .selectOption({ label: locale.label });
    await expect(page.locator("main[data-pagefind-body]")).toHaveAttribute("lang", locale.lang);
    await expect(page.getByText(locale.fallback, { exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: locale.search, exact: true }).click();
    await page.getByRole("dialog").getByRole("textbox").fill("Mash");
    await expect(
      page.locator(`dialog a[href^="/${locale.path}/search-languages/"]`).first(),
    ).toBeVisible();
    const hrefs = await page
      .locator('dialog a[href^="/"]')
      .evaluateAll((links) => links.map((link) => link.getAttribute("href") ?? ""));
    expect(hrefs.every((href) => href.startsWith(`/${locale.path}/search-languages/`))).toBe(true);
    await page.keyboard.press("Escape");
    await page.goto(`/${locale.path}/`);
    await expect(page.locator("main")).toHaveAttribute("lang", "en");
  });
}

for (const [from, to] of [
  ["/compare/", "/"],
  ["/es/compare/", "/es/"],
  ["/fr/compare/", "/fr/"],
  ["/zh-cn/compare/", "/zh-cn/"],
  ["/ja/compare/", "/ja/"],
]) {
  test(`${from} leads to ${to}`, async ({ page }) => {
    await page.goto(from);
    await expect(page).toHaveURL(to);
  });
}

for (const [locale, menu, demo] of [
  ["es", "Menú", "Prueba la demo"],
  ["fr", "Menu", "Essayer la démo"],
]) {
  test(`on a phone the ${locale} menu's links wrap inside it`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`/${locale}/installation/`);
    await page.getByRole("button", { name: menu, exact: true }).click();
    const links = page.locator("nav.sidebar .mash-menu-top a.mash-nav");
    await expect(links.filter({ hasText: demo })).toBeInViewport({ ratio: 1 });
    for (const link of await links.all()) {
      const box = await link.boundingBox();
      expect(box && box.x + box.width).toBeLessThanOrEqual(390);
    }
  });
}

test("the language picker retains supported section bookmarks", async ({ page }) => {
  const picker = page.getByRole("combobox", { name: "Seleccionar idioma" });
  await page.goto("/es/installation/#what-setup-changes");
  await picker.selectOption({ label: "Français" });
  await expect(page).toHaveURL("/fr/installation/#what-setup-changes");
  await expect(page.locator("#what-setup-changes")).toBeAttached();
  await page.goto("/es/installation/#no-such-heading");
  await picker.selectOption({ label: "Français" });
  await expect(page).toHaveURL((url) => url.pathname === "/fr/installation/" && url.hash === "");
});

test("the footer and missing page lead to the reader's language", async ({ page }) => {
  await page.goto("/fr/guides/");
  const footer = page.getByRole("navigation", { name: "Pied de page" });
  await expect(footer.getByRole("link", { name: "Documentation" })).toHaveAttribute(
    "href",
    "/fr/guides/",
  );
  await expect(footer.getByRole("link", { name: "Confidentialité" })).toHaveAttribute(
    "href",
    "/fr/privacy/",
  );
  await expect(footer.getByRole("link", { name: "Obtenir de l’aide" })).toHaveAttribute(
    "href",
    "/fr/troubleshooting/",
  );
  await page.goto("/ja/no-such-page/");
  await expect(page.locator("html")).toHaveAttribute("lang", "ja");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("ページが見つかりません");
  const actions = page.locator(".mash-missing");
  await expect(actions.getByRole("link", { name: "ホーム" })).toHaveAttribute("href", "/ja/");
  await expect(actions.getByRole("link", { name: "ドキュメント" })).toHaveAttribute(
    "href",
    "/ja/guides/",
  );
});
