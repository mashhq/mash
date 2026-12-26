<script lang="ts">
import { untrack } from "svelte";
import {
  documents,
  monthDefinition,
  type ReportDefinition,
  type SavedDocument,
} from "../lib/reportDocuments";
import ReportContents from "./ReportContents.svelte";
import ReportScope from "./ReportScope.svelte";

// The parent keys the editor by saved revision, so a newer definition never
// silently replaces a draft someone is editing.
let {
  saved = null,
  initial,
  timeZone,
  onsave,
  oncancel,
}: {
  saved?: SavedDocument | null;
  initial?: ReportDefinition;
  timeZone: string;
  onsave: (saved: SavedDocument) => void;
  oncancel: () => void;
} = $props();
let draft = $state<ReportDefinition>(
  untrack(() =>
    structuredClone($state.snapshot(saved?.definition ?? initial ?? monthDefinition(timeZone))),
  ),
);
let saving = $state(false);
let error = $state("");
function change(next: ReportDefinition) {
  draft = next;
  error = "";
}
async function save() {
  if (saving) return;
  saving = true;
  error = "";
  try {
    const response = await documents({
      action: "save",
      definition: draft,
      ...(saved ? { id: saved.id, expected_revision: saved.revision } : {}),
    });
    const report = response.reports[0];
    if (!report) throw new Error("Ragabond did not return the saved report.");
    onsave(report);
  } catch (failure) {
    error = failure instanceof Error ? failure.message : "Could not save this report.";
  } finally {
    saving = false;
  }
}
</script>

<form class="editor" onsubmit={(event) => { event.preventDefault(); void save(); }}>
  <header><h2>{saved ? "Edit report" : "New report"}</h2><p>Set the scope and contents, then read the measured facts and choose which sections to write.</p></header>
  <label class="name">Report title<input required maxlength="160" value={draft.name} oninput={(event) => change({ ...draft, name: event.currentTarget.value })} /></label>
  <ReportScope definition={draft} onchange={change} />
  <ReportContents definition={draft} onchange={change} />
  {#if error}<p role="alert">{error}</p>{/if}
  <footer><button class="btn primary" type="submit" disabled={saving}>{saving ? "Saving…" : "Save and read"}</button><button class="btn" type="button" disabled={saving} onclick={oncancel}>Cancel</button><small>Saving does not call a model.</small></footer>
</form>

<style>
  .editor { display: grid; gap: 24px; min-width: 0; }
  header { display: grid; gap: 8px; }
  h2, p { margin: 0; }
  h2 { color: var(--text-strong); font-size: 20px; }
  p, small { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .name { display: grid; gap: 8px; font-size: 13px; }
  input { min-width: 0; width: 100%; padding: 12px; font-size: 16px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-well); color: var(--text-strong); }
  footer { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
  footer small { flex-basis: 100%; }
</style>
