import { describe, expect, it } from "vitest";
import { insightFixture } from "../demo/insights";
import { reflectionContext } from "../demo/reflection";
import { reflectionWriteup } from "../demo/reflectionWriteup";
import {
  areaChats,
  contextChats,
  hourChats,
  hourChatsQuery,
  hourName,
  repositoryChats,
} from "./reflectionChats";
import { periodChoices } from "./reflectionPeriod";

const now = Date.UTC(2026, 11, 9, 12);
const [, november] = periodChoices(now, "Europe/Berlin");
if (!november) throw new Error("No period");
const wire = { start: november.start, end: november.end, time_zone: november.timeZone };
const context = reflectionContext(wire);
const writeup = reflectionWriteup(wire);

describe("the chats behind a mark on Your month", () => {
  it("names an hour of the week as the page says it", () => {
    expect(hourName(2, 16)).toBe("Tuesday 4 PM");
    expect(hourName(1, 0)).toBe("Monday 12 AM");
    expect(hourName(7, 12)).toBe("Sunday 12 PM");
  });

  it("asks for an hour's chats over the period, in its zone, as the heatmap counts prompts", () => {
    const query = hourChatsQuery(november, [{ id: "demo-laptop", node: "laptop" }], 2, 16);
    expect(query.parameters).toEqual({ tz: "Europe/Berlin", weekday: 2, hour: 16 });
    expect(query.nodes).toEqual(["laptop"]);
    expect(query.selection).toEqual({
      start: Date.parse(november.start),
      end: Date.parse(november.end),
    });
    expect(query.sql).toContain("m.origin = 'person'");
    expect(query.sql).toContain("extract(isodow FROM timezone($tz, m.created_at)) = $weekday");
    expect(query.sql).toContain("extract(hour FROM timezone($tz, m.created_at)) = $hour");
  });

  it("reads the chats an hour's query found, each with its prompts that hour", () => {
    const query = hourChatsQuery(november, null, 2, 16);
    const chats = hourChats(insightFixture(query.sql, query.parameters, now));
    expect(chats.length).toBeGreaterThan(0);
    expect(chats[0]?.detail).toMatch(/^\d+ prompts? that hour$/);
    expect(new Set(chats.map((chat) => chat.id)).size).toBe(chats.length);
    const quiet = hourChatsQuery(november, null, 7, 4);
    expect(hourChats(insightFixture(quiet.sql, quiet.parameters, now))).toEqual([]);
  });

  it("lists a topic's chats from the context, the busiest first", () => {
    const topic = writeup.topics[0];
    if (!topic) throw new Error("No topic");
    const chats = contextChats(context, topic.chats);
    expect(chats.map((chat) => chat.id).sort()).toEqual(
      topic.chats.map((ref) => ref.chat_id).sort(),
    );
    const prompts = chats.map((chat) => Number(chat.detail.match(/(\d+) prompts?$/)?.[1]));
    expect(prompts).toEqual([...prompts].sort((a, b) => b - a));
    expect(contextChats(context, [{ source_id: "nowhere", chat_id: "missing" }])).toEqual([]);
  });

  it("lists a repository's chats, and an area's of the month or of one project", () => {
    const repository = context.repositories[0]?.name ?? "";
    const inRepository = repositoryChats(context, repository);
    expect(inRepository.length).toBe(
      context.chats.filter((chat) => chat.repository === repository).length,
    );
    expect(inRepository.every((chat) => chat.detail.startsWith(`${repository} ·`))).toBe(true);
    const area = writeup.areas.find((tag) => tag.projects.length > 0);
    if (!area) throw new Error("No area with projects");
    expect(areaChats(context, area, null)).toHaveLength(area.chats.length);
    const project = area.projects[0]?.name ?? "";
    const scoped = areaChats(context, area, project);
    expect(scoped.every((chat) => chat.detail.startsWith(`${project} ·`))).toBe(true);
  });
});
