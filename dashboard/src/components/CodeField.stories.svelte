<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import CodeField from "./CodeField.svelte";

// A field for typing code, coloured as it is typed: the Insights editor's
// read-only SQL and its bound parameters.
const sql = `SELECT agent, count(*) AS chats
FROM chats
WHERE started_at >= $from -- the period's start
GROUP BY agent
ORDER BY chats DESC
LIMIT 10`;
const json =
  '{\n  "from": "2026-11-01T00:00:00Z",\n  "to": "2026-12-01T00:00:00Z",\n  "limit": 10\n}';
const { Story } = defineMeta({
  title: "Blocks/CodeField",
  component: CodeField,
  args: { id: "story-sql", language: "sql", value: sql, rows: 8 },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="SQL"><CodeField id="case-sql" language="sql" value={sql} rows={8} /></Case>
    <Case label="JSON parameters"><CodeField id="case-json" language="json" value={json} rows={5} /></Case>
    <Case label="empty, with its placeholder"><CodeField id="case-empty" language="sql" value="" rows={3} placeholder="SELECT agent, count(*) FROM chats GROUP BY agent" /></Case>
    <Case label="a long line wraps under its colours"><CodeField id="case-long" language="sql" value={`SELECT ${Array.from({ length: 14 }, (_, index) => `column_${index}`).join(", ")} FROM messages`} rows={4} /></Case>
  </Cases>
</Story>
