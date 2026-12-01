# Developing Mash for Raycast

```sh
npm install
npm run dev     # opens the extension in Raycast
npm test        # the parsing and link tests
npm run lint
```

The extension uses npm, as Raycast's Store expects a `package-lock.json`.

## What the extension needs from Mash

The extension and Mash are released separately, so an installed extension can
meet an older or newer Mash. Everything it needs from Mash is listed in
`contract.json`: the commands it runs, the fields it reads from their JSON,
and the `mash://` links it builds. `src/contract.test.ts` fails when the
extension asks for something the file does not list, and Mash's own tests
check that `mash` provides what it does list. When the extension needs
another command, flag or field, add it to `contract.json` in the same change.
The rules for changing either side are in
[`docs/internal/raycast-contract.md`](../docs/internal/raycast-contract.md).

## Before submitting to the Store

- **`author`**: James's Raycast username, `james_ko`. There is no `owner`:
  Raycast doesn't accept new public extensions under an organization yet, and
  its checks fail when a new public extension sets one.
- **Icon**: `assets/mash.png`, 512 × 512, is the tile of
  `desktop/icons/mash-app.svg` alone, filling the canvas (the SVG drawn with
  `viewBox="100 100 824 824"`). The app icon's own margin is left out,
  because Raycast frames an extension's icon itself, and with the margin Mash
  showed smaller than its neighbours in the Store.
- **Screenshots**: `metadata/mash-1.png` to `mash-5.png`, 2000 × 1250 PNG, in
  dark mode on a near-black background:
  a search with matches, the glance beside it (⌘Y), the action panel,
  Search Memory and the latest chats. They were taken from made-up chats in a
  separate home folder (the **Mash Executable** preference pointed at a
  wrapper that sets `HOME`), never real history. Retake them the same way when the UI changes.
  The README shows three of them from `media/` (`search.png`, `glance.png`,
  `memory.png`: screenshots 1, 2 and 4), where Raycast expects a README's
  pictures; `tools/mac-vm.sh store-shots` refreshes both folders.

## The Store copy

The extension in [raycast/extensions](https://github.com/raycast/extensions)
leaves out what only this repository needs: the tests and `contract.json`,
`vitest` and its `test` script, `knip` with its script and `knip.json`, and
this file. `packaging/raycast-store.sh` makes that copy, with its
own `package-lock.json`, ready to publish with `npx ray publish` from a clean
git checkout. `tools/test-raycast-store.sh` checks what the copy leaves out.
