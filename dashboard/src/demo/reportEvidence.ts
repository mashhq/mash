// Scoped facts count the demo's actual excerpts; whole-month prose is reused only for its scope.
import { providerOf } from "../lib/agents";
import type { ReportDefinition } from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";
import { dayOf, zoneOffset } from "../lib/zoneDays";
import { chats } from "./history";
import { demoDate, reflectionContext } from "./reflection";

export function evidence(definition: ReportDefinition, period: Wire["Period"], now: number) {
  const { scope } = definition;
  const start = Date.parse(period.start),
    end = Date.parse(period.end);
  const month = definition.period.mode === "month" ? { start, end } : null;
  const selected = chats.filter((chat) => {
    const time = demoDate(chat, now, month);
    return (
      time >= start &&
      time < end &&
      (!scope.exclude_subagents || !chat.subagent) &&
      (!scope.projects || scope.projects.includes(chat.project)) &&
      (!scope.nodes || scope.nodes.includes(chat.machine)) &&
      (!scope.sources || scope.sources.includes(`demo-${chat.machine}`)) &&
      (!scope.agents || scope.agents.includes(providerOf(chat.agent))) &&
      (!scope.exporters || scope.exporters.some((name) => chat.agent === `custom:${name}`))
    );
  });
  const context = reflectionContext(period);
  const example =
    definition.period.mode === "month" &&
    scope.exclude_subagents &&
    !scope.projects &&
    !scope.nodes &&
    !scope.sources &&
    !scope.agents &&
    !scope.exporters;
  if (example) return { context, selected, example };
  const prompts = (chat: (typeof chats)[number]) =>
    chat.messages.filter((message) => message.role === "user").length;
  const total = selected.reduce((sum, chat) => sum + prompts(chat), 0);
  const rows = selected.map((chat) => ({
    ref: { source_id: `demo-${chat.machine}`, chat_id: chat.id },
    title: chat.title,
    first_prompt:
      chat.messages.find((message) => message.role === "user")?.content.slice(0, 280) ?? "",
    repository:
      chat.repository
        .split("/")
        .at(-1)
        ?.replace(/\.git$/, "") ?? chat.project,
    agent: chat.agent,
    machine: chat.machine,
    prompts: prompts(chat),
    started_at: new Date(demoDate(chat, now, month)).toISOString(),
    started: null,
    cluster: null,
    interruptions: null,
    pushback: null,
  }));
  const tally = (key: (row: (typeof rows)[number]) => string) => {
    const totals = new Map<string, { chats: number; prompts: number }>();
    for (const row of rows) {
      const old = totals.get(key(row)) ?? { chats: 0, prompts: 0 };
      totals.set(key(row), { chats: old.chats + 1, prompts: old.prompts + row.prompts });
    }
    return [...totals].map(([key, counts]) => ({
      key,
      ...counts,
      share: total ? counts.prompts / total : 0,
    }));
  };
  const machines = tally((row) => row.machine).map(({ key, ...counts }) => ({
    node: key,
    ...counts,
  }));
  const repositories = tally((row) => row.repository).map(({ key, ...counts }) => ({
    name: key,
    ...counts,
  }));
  const scoped: Wire["Context"] = {
    ...context,
    chats: rows,
    coverage: {
      ...context.coverage,
      chats_in_period: rows.length,
      chats_listed: rows.length,
      messages_read: selected.reduce((sum, chat) => sum + chat.messages.length, 0),
      sample_messages: 0,
      sources: machines.map(({ node }) => ({
        id: `demo-${node}`,
        node,
        revision: 1,
        record_revision: "demo-1",
        schema_version: 62,
        coverage: "complete",
      })),
      subagent_chats_excluded: 0,
      warnings: [
        "Counts from fictional demo excerpts. Scoped prose and memory analysis require your own Ragabond installation.",
      ],
    },
    read: {
      chats: rows.length,
      agents: [...new Set(rows.map((row) => row.agent))],
      machines: machines.map((row) => row.node),
    },
    numbers: {
      prompts: total,
      automated_messages_excluded: 0,
      copied_prompts_excluded: 0,
      days_active: new Set(rows.map((row) => dayOf(Date.parse(row.started_at), period.time_zone)))
        .size,
      days_in_period: Math.round(
        (Date.parse(dayOf(end, period.time_zone)) - Date.parse(dayOf(start, period.time_zone))) /
          86400000,
      ),
      busiest_weekday: null,
      peak_hour: null,
    },
    repositories,
    machines,
    agents: tally((row) => row.agent).map(({ key, ...counts }) => ({ agent: key, ...counts })),
    projects: repositories.map((row) => ({
      ...row,
      person_chats: row.chats,
      interruptions: null,
      pushback: null,
    })),
    repeated_instructions: [],
    similar_instructions: [],
    repeated_commands: [],
    interruptions: null,
    friction: null,
    friction_unmeasured: "not_scored",
    late_sessions: {
      after_hour: 0,
      before_hour: 5,
      sessions: rows.filter((row) => {
        const time = Date.parse(row.started_at);
        return new Date(time + zoneOffset(time, period.time_zone)).getUTCHours() < 5;
      }).length,
      top_repository: null,
    },
    sample: [],
    memory: null,
  };
  return { context: scoped, selected, example };
}

export function activityRows(
  context: Pick<Wire["Context"], "chats" | "period">,
  hour?: { weekday: number; hour: number },
) {
  const buckets = new Map<string, number[]>();
  const matching: (string | number)[][] = [];
  for (const chat of context.chats) {
    if (!chat.started_at) continue;
    const instant = Date.parse(chat.started_at);
    const local = new Date(instant + zoneOffset(instant, context.period.time_zone));
    const weekday = ((local.getUTCDay() + 6) % 7) + 1,
      h = local.getUTCHours();
    if (hour && hour.weekday === weekday && hour.hour === h)
      matching.push([chat.ref.chat_id, chat.machine, chat.title, chat.agent, chat.prompts]);
    const key = `${weekday}:${h}`;
    const old = buckets.get(key);
    buckets.set(key, [weekday, h, (old?.[2] ?? 0) + chat.prompts]);
  }
  return hour ? matching : [...buckets.values()];
}

export function excerptActivity(
  selected: typeof chats,
  now: number,
  timeZone: string,
  hour?: { weekday: number; hour: number },
) {
  const rows = selected.map((chat) => ({
    ref: { source_id: `demo-${chat.machine}`, chat_id: chat.id },
    title: chat.title,
    first_prompt: "",
    agent: chat.agent,
    machine: chat.machine,
    repository: null,
    prompts: chat.messages.filter((message) => message.role === "user").length,
    started_at: new Date(now - chat.daysAgo * 86400000).toISOString(),
    started: null,
    cluster: null,
    interruptions: null,
    pushback: null,
  }));
  return activityRows({ chats: rows, period: { start: "", end: "", time_zone: timeZone } }, hour);
}
