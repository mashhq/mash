# Find themes and related chats

Open **Insights → Themes** to see recurring subjects in your conversations or
find chats that belong together. Choose **Change** to select all chats, a few
chats or one conversation, then run either analysis. Install the optional
Insights runtime first. [Install Insights](insights.md#install-insights)

## Explore your history

**Recurring themes** shows subjects over time, labelled with recurring words.
A conversation can contribute to several themes. Select a theme to open its
supporting chats, or switch to **Summary** to compare their overall weight.

**Related chats** groups conversations by meaning. Select a group to see its
members. Automatic grouping can leave unusual conversations ungrouped. The
map places similar conversations near one another through a two-dimensional
projection, so some detail from the original similarities is lost.

The selection controls determine what gets analysed.

- **All chats** uses your chosen period, project, agent and machine filters.
- **Choose chats** analyses the conversations you select. Picker filters help
  find those conversations. Their full dialogue is eligible once selected.
- **One chat** analyses individual turns within a conversation.

The default text selection uses your messages. Choose **Full dialogue** to
include assistant responses. Tool calls and their outputs are excluded.
Date filters include messages from the start up to, but excluding, the end.
Messages without timestamps are counted in the exclusions when dates apply.

Open **Details** to change the number of themes or groups, inspect coverage
and sources, or copy a Python example for the current selection. The result
shows how many chats or turns were analysed. If a selection exceeds the run's
limits, narrow it before trying again.

Both analyses run locally without an API key. Themes use word frequencies and
nonnegative matrix factorization. Related chats use your installed embedding
model, with HDBSCAN for automatic groups or KMeans for a chosen group count.
Install missing models explicitly with `mash models install`.

Labels are extracted keywords. Common English words are omitted, and repeated
instructions can still become prominent themes. Open the supporting chats to
understand what a label represents. A narrower selection can help you explore
a particular project or conversation.

## Save and revisit

Choose **Save view** to retain the selection and analysis settings. Keep the
selected dates or choose a rolling window, such as the last 30 days. Open a
saved view to run it against current history. **Refresh** recomputes an open
result.

Select **SVG** to save the chart or **CSV** to save its plotted data. Exports
are copies that can contain sensitive history. Forgetting source history
invalidates managed results, while files you exported remain yours to manage.

## Analyse with Python

Add the SDK to your Python project from a Mash source checkout.

```sh
uv add /path/to/mash/insights
```

Find six recurring themes and save a chart of their weekly activity.

```python
from datetime import UTC, datetime
from mash import insights

scope = insights.AnalysisScope(start=datetime(2026, 11, 1, tzinfo=UTC))
with insights.connect() as mash:
    themes = mash.topics(scope=scope, topic_count=6, seed=42)

themes.timeline(interval="week").chart(
    kind="stacked_area", x="period", y="weighted_units", color="label"
).save("themes.html")

examples = themes.members(themes.topics[0].id, limit=20)
```

Use the source-qualified chat references from your results to examine a smaller
selection. This example groups the turns in one chat.

```python
chat = themes.units[0].ref
scope = insights.AnalysisScope(chats=(
    insights.ChatRef(source_id=chat.source_id, chat_id=chat.chat_id),
))
with insights.connect() as mash:
    groups = mash.clusters(
        scope=scope, unit="turn", text="dialogue", group_count="auto", seed=42
    )

groups.map().chart(
    kind="scatter", x="x", y="y", color="label"
).save("related-turns.svg")
```

Use `insights.connect(shared=True)` for your configured shared group.
`mash.preview_analysis(scope=scope)` reports selection coverage before fitting
a model. An explicit `sample_size` requests a seeded sample, recorded in the
result's coverage. Theme weights describe each item's mixture of subjects.
A chat active in several weeks contributes to each of those weeks.

The SDK records the algorithm, settings, source revisions and software versions
with each result. The chart uses the same Vega-Lite specification as the
dashboard and can also be exported as PNG, SVG or offline HTML. Continue with
the [SQL and chart examples](insights.md#use-python).
