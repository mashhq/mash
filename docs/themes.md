# Find themes and related chats

Open **Insights → Themes** to see recurring subjects in your conversations or
find chats that belong together. Choose **Change** to select all chats, a few
chats or one conversation, then run either analysis. The Mash service's
Insights runtime does the work. It is off until you run
`mash insights install` on the computer that runs the service.
[Where Insights runs](insights.md#where-insights-runs)

## Explore your history

**Recurring themes** shows word clouds labelled with recurring words. Choose a
theme card to explore its words and supporting chats. Larger words have stronger
association with that theme. **Inspect chart values** includes every returned
term and its weight. Clouds resize to fit the available space. If the words
cannot all fit, a labelled alternative shows every term in weight order.
**View all** opens the full list ordered by association score. NMF and LDA
fitting has been retired. Historical saved results keep their original mixture
weights, supporting conversations and unclassified evidence; reading them does
not rerun a model or change their algorithm.
BERTopic assigns each conversation to at most one theme. Switch to **Over time**
to see weekly activity or **Summary** to compare overall weights or assigned counts.

**Related chats** groups conversations by meaning. **Groups** arranges chats in
compact, coloured regions on one chart. Each point is a chat, and its region
shows which group it belongs to. Automatic grouping can leave unusual
conversations ungrouped.

**Map** positions conversations by their projected similarity. That projection
loses some detail, so members of a group can appear far apart. Use this view to
explore the relationships within and between groups.

Both views show every analysed chat and zoom from the whole picture down to
one conversation. Hold Ctrl (⌘ on a Mac) and scroll, or pinch a trackpad, to
zoom in until a crowded group separates into its chats, and drag to move;
scrolling alone moves the page. On a phone or tablet one finger scrolls the
page and two move and zoom the map, or tap **Tap to explore** to move it with
one finger until you tap **Done**. The buttons on the map and the `+`, `-`,
`0` and arrow keys do the same. Select a group's name to zoom into it. Select a point to see that chat's title and group, then **Open chat**
to read it or **View group** to list the group's supporting chats.

The selection controls determine what gets analysed.

- **All chats** uses your chosen period, project, agent and machine filters.
- **Choose chats** analyses the conversations you select. Picker filters help
  find those conversations. Their full dialogue is eligible once selected.
- **One chat** analyses individual turns within a conversation.

The default text selection uses your messages. Choose **Full dialogue** to
include assistant responses. Tool calls and their outputs are excluded.
In the dashboard, From and Through are days in your home time zone, the one
Your month uses: the selection runs from midnight on the first to midnight
after the last there, and the starting selection is the last 30 of those days.
Date filters include messages from the start up to, but excluding, the end.
Messages without timestamps are counted in the exclusions when dates apply.

Open **Refine** to adjust an analysis, or **Details** in a result to copy its
Python example with the current selection and settings. The result
shows how many chats or turns were analysed. If a selection exceeds the run's
limits, narrow it before trying again.

All three modes run locally without an API key. Default theme discovery uses
word frequencies. BERTopic, related chats, semantic focus and supplied categories
use your installed embedding model. Install missing models explicitly with
`mash models install`.

Labels are the keywords a theme uses more than the other themes do. Common
English words and conversational filler ("like", "just", "ok", "sure") are
omitted, as are words found in more than half of ten or more chats or turns and,
with twenty or more, words found in only one. A theme holding over 2.5 times an
even share of the weight is marked **Broad** and listed last: it usually
collects general conversation rather than one subject. Repeated instructions can
still become prominent themes. Open the supporting chats to understand what a
label represents. A narrower selection can help you explore
a particular project or conversation.

Refreshing with more conversations can change the discovered themes. Keep the
same selection, settings and seed when reproducing a run. For tracking named
subjects over time, supply categories with descriptions and examples so each
run measures the same subjects. Refresh saved analyses to apply updated scoring.

## Follow a project's phases

The project timeline is experimental. Its phase labels are extracted
keywords, and on real history they are often generic words rather than names
for the work. Read the supporting conversations before relying on a phase,
and expect its labels and grouping to change in later releases.

Open **Insights → Project timeline** and choose a project and period. Run the
analysis to see when each theme was active. Bands can overlap, and a theme that
returns later gets another band. Analysing turns lets a long conversation
contribute to different phases as the work changes.

Select a band to inspect its dates and supporting conversations. Open a source
to read the original messages. The activity strip shows the analysed history
over the same period. Zoom into a shorter period and move backward or forward
to explore it. On a phone, phases appear in date order with their supporting
details below the selected phase. Long lists show 30 entries per page, with
page controls to reach the rest. On a larger screen, **Browse phases and changes**
opens the same chronological list.

Dense timelines show outlined groups labelled with their phase count. Select
one to explore its first phase. Mash zooms into the individual bands and gaps,
or opens the phase in the chronological list when the range remains crowded.
The chronological list includes every phase and change in the selected range.

Suggested labels come from the theme analysis. Edit a label to give a phase a
name you recognize, then save the view to retain it. You can also supply your
own categories, such as research, implementation and testing, through the
existing theme settings. Category matching uses your installed embedding model.

Open **Refine → What counts as a phase** to adjust the minimum activity share
and supporting count for each day, week or month. Theme qualification applies
across the whole selection. Phase thresholds determine which periods form bands.

Change markers indicate shifts in the leading theme. Review their supporting
conversations when interpreting what happened. Claims that a feature shipped
or a project reached a milestone require evidence in the original messages.

A timeline's days, weeks and months are calendar bins in your home time zone,
the one Your month uses (`[analytics] time_zone`, or **Settings**): a day runs
from midnight to midnight there, including the 23- and 25-hour days when
clocks change, and weeks begin on Monday. The axis and phase dates name the
zone, such as "America/New_York time". A saved timeline keeps the zone it was
built in, and one built before Mash counted in the home zone is labelled UTC
until you build it again. A period labelled **No analysed conversations** has no dated
analysed units in this result. Filters, sampling and missing timestamps affect
what the timeline can show. A quiet period alone cannot establish whether
work stopped or history is missing. Source coverage and exclusions remain
available with the result.

### Build a timeline in Python

Use the project value recorded in your history. This example analyses turns
and groups their activity by day.

```python
from mash import insights

with insights.connect() as mash:
    timeline = mash.project_timeline(
        scope=insights.AnalysisScope(projects=("/path/to/your/project",)),
        topic_count=6,
        interval="day",
    )

phases = timeline.table()  # one row per phase: start, end and theme
print(phases.to_csv())

if timeline.phases:
    phase = timeline.phases[0]
    evidence = timeline.members(phase.id)
    for member in evidence.members:
        print(member.ref, member.title)
```

An existing topic result can produce the same view with
`themes.project_timeline(interval="week")`. Choose `day`, `week` or `month` for
the date bins. A phase joins consecutive qualifying bins for the same theme.
`min_share` sets the minimum theme share in a bin. Historical NMF/LDA results use the average
topic weight across that bin's analysed units. Category and assigned-topic
analyses use the fraction of units matching the theme. `min_units` sets the
minimum supporting count. `mash.project_timeline` defaults to three units and
twice an even share (0.25 for eight topics), so a theme that merely holds its
part of every period does not form a phase. Increase these thresholds to focus
on more sustained work. These controls affect the phase boundaries. Phase
records keep whole calendar bins; the chart draws each band to the day after
its last dialogue.

The returned timeline retains its sources, coverage and supporting unit
identities. Its JSON can be saved with `timeline.model_dump_json()` and read
with `insights.ProjectTimeline.model_validate_json(...)`. `timeline.table()`
returns the phases as rows with a `range_bar` chart hint to draw them from.

## Refine what Mash finds

Start with a project and period you recognize, then inspect the conversations
behind a few themes. **Refine** gives you four ways to refine the result.

### Choose the text

Exclude subagent chats using the markers recorded by their agents. A task-like
title alone does not determine whether a chat is a subagent.

Repeated-passage cleanup removes paragraphs of at least 80 characters that
appear in at least three selected chats, after normalizing whitespace. These
can include instructions or conversation text inherited by a fork. Review the
removal counts when you enable it.

**Remove runtime notices** excludes complete, standalone agent-session status
notices marked `side-sessions-event`, and lines reading
`[Request interrupted by user]`, from the analysed text. This can help when
automated session updates dominate a conversation. Details shows how many
notices were removed. Quoted examples, code blocks and incomplete notices are
retained, and source links open the original messages.

You can also exclude words, phrases and filesystem paths. Analysis exclusions
change the text used to find themes and groups. Label exclusions affect the
displayed keywords and word clouds while preserving the measured associations.
Your original conversations remain available through their source links.

### Set what qualifies

Require a theme to have support from a minimum number of distinct chats,
active days or projects. The association threshold determines which chats
count as supporting a theme. For historical NMF/LDA results, a threshold of `0.2`
requires at least 20% of a chat's topic weight.
That share is relative to the other discovered themes. A short message can
have a large share with little evidence, so check the supporting dialogue.
BERTopic gives each assigned chat a membership value of one. Its support counts
are based on assigned chats. The theme must meet the chosen minimum chat, day
and project requirements.

New dashboard analyses start with support from three chats, two days and
one project. Historical mixture results retain their recorded association threshold. Selecting
fewer chats or a shorter period adjusts these starting requirements. A
single-chat selection starts with one supporting chat and no minimum days or
projects. Review the values under
**Refine → What counts as a theme**. Once you customize them, your choices stay
fixed when the selection changes. Saved charts retain their recorded settings.

Support counts use distinct chats across machines, days and recorded project
names. Days, and the weeks of **Themes over time**, are counted in the home
time zone, as the timeline's are; the theme's details name the zone. Chats without a project cannot contribute a project. With turn
analysis, several turns from one chat still contribute just one distinct chat.

Themes below your requirements remain inspectable with the reason they were
excluded. If nothing qualifies, lower a requirement or broaden your selection.
The remaining topic weights retain their original values.

### Focus on a subject

Describe a subject, such as “Improving search and indexing performance”, and
choose a minimum similarity. Mash compares each selected chat or turn with
that description using local embeddings before fitting the analysis. Results
include the excluded items and their similarities.

The preview reports text preparation. Semantic filtering happens when you
run the analysis. Long conversations can span several subjects, so turn scope
can help when exploring a narrow question within one conversation.

### Supply your categories

Use named categories when you already know the subjects you want to examine.
Give each a description and optional examples. Mash compares chats or turns
with the categories using local embeddings. An item can match several
categories. Items below every matching threshold stay **Unclassified**.

The score is cosine similarity. Higher values mean a closer match to the
category description and examples. Category charts count matching items, and
the supporting conversations let you check whether the matches are useful.
Minimum chat, day and project requirements also apply to categories.

### Change the method or display

NMF and LDA fitting is retired; their settings remain readable in saved results.
Advanced settings retain optional BERTopic for discovering themes,
HDBSCAN for automatic related-chat groups and KMeans for a chosen group count.
BERTopic discovers themes using local embeddings and labels them with recurring
words. Automatic theme counts can leave conversations unclassified, including
all conversations when no group forms. A fixed theme count assigns each usable
chat to one theme. Choose **Topic model → BERTopic · semantic groups**, then
**Automatic** or **Fixed count** under **Number of themes**.
[Install the BERTopic extra](insights.md#use-a-local-runtime-instead)

Automatic related-chat analyses use HDBSCAN on embeddings. Its minimum group
size and `min_samples` control which density patterns form groups. The optional
semantic density method first reduces embeddings to five dimensions with UMAP.
Its groups can vary with the seed, so inspect their supporting chats when
trying it. KMeans assigns every usable item to a group.

UMAP, PCA and t-SNE offer different two-dimensional views of the same group
memberships. Inspect the supporting chats when judging a group. You can hide
ungrouped points while retaining their counts, show excluded themes, and give
a theme or group a display name. Names follow the exact result they describe,
so a changed membership can require a new name.

Word clouds offer a single accent or a multicolor palette. You can also choose
colors for individual words or phrases. These choices are saved with the view
and included in chart exports. Word size continues to show association, while
color lets you style the cloud and emphasize words you choose.

After changing settings, compare the previous and current counts and evidence.
Comparisons are available while both results refer to the same source
revisions. Changes to source history clear that comparison.

## Save and revisit

Choose **Save chart** to retain the selection and analysis settings. Keep the
selected dates or choose a rolling window, such as the last 30 days. Open a
saved chart to run it against current history. Saved charts retain the controls,
category descriptions and display settings. **Refresh** recomputes an open result.

Select **SVG** to save the chart or **CSV** to save its plotted data. Exports
are copies that can contain sensitive history. Forgetting source history
invalidates managed results, while files you exported remain yours to manage.

## Analyse with Python

Add the SDK to your Python project from a Mash source checkout.

```sh
uv add /path/to/mash/insights
```

Find six recurring themes and chart their weekly activity.

```python
from datetime import UTC, datetime
from mash import insights

scope = insights.AnalysisScope(start=datetime(2026, 11, 1, tzinfo=UTC))
with insights.connect() as mash:
    themes = mash.topics(scope=scope, topic_count=6, seed=42)

weekly = themes.timeline(interval="week").to_pandas()
weekly.pivot_table(
    index="period", columns="label", values="weighted_units", fill_value=0
).plot.area()

examples = themes.members(themes.topics[0].id, limit=20)
words = themes.wordcloud(themes.topics[0].id)  # the theme's weighted terms
```

The SDK counts days and weeks in UTC unless you name a zone: pass
`time_zone="Europe/Berlin"` (any IANA name) to `topics`, `clusters` or
`project_timeline` to count them as the dashboard does in your home zone.

### Curate topics in Python

Use explicit cleanup and support settings when conversational filler dominates
a result. This example analyses individual turns in the selected conversation.
Replace the source and chat IDs with the IDs from your history.

```python
scope = insights.AnalysisScope(chats=(
    insights.ChatRef(source_id="YOUR_SOURCE_ID", chat_id="YOUR_CHAT_ID"),
))
with insights.connect() as mash:
    themes = mash.topics(
        unit="turn", scope=scope, topic_count=6, seed=42,
        controls=insights.AnalysisControls(
            acknowledgement_mode="exclude",
            keyword_diversity=0.6,
            qualification=insights.TopicQualification(
                min_units=3, min_weight=0.2,
            ),
        ),
    )

print(themes.other_summary())
print(themes.other_members(reason="acknowledgement_excluded", limit=20))
for theme in themes.topics:
    print(theme.id, theme.label, theme.qualification)
    print(themes.members(theme.id, limit=3))
```

When a Python call passes no `controls`, it uses
`insights.AnalysisControls.cleaned()`: runtime notices, repeated passages and
standalone acknowledgements are removed. Pass your own `AnalysisControls` to
choose otherwise; its field defaults keep everything, as saved analyses
expect. The `exclude` acknowledgement mode removes whole messages containing
only a small English allowlist such as “yes”, “okay”, “sure”, “sounds good”,
“go ahead” or repeated “ok”. It preserves longer requests such as “yes, use Rust”,
quoted examples and code. Counts and source references remain available.

For turn analysis, `acknowledgement_mode="context"` keeps a standalone
acknowledgement and adds up to 4,000 trailing characters from the preceding
selected substantive turn in the same source and chat. The selected text mode,
date range and cleanup also apply to that context. `context_refs` identifies
the borrowed turn. A turn with no available context keeps its selected text,
and `preparation_changes.context_unavailable_units` counts it. Sampling follows
context preparation, so a referenced context turn can fall outside the sample.

Keyword diversity balances measured term weight against overlap with already
selected words. A value of `0.6` favors a wider vocabulary. Word sizes retain
the measured associations. The default `0` preserves weight ranking.

The support threshold applies separately to each theme. `min_units=3` requires
three supporting turns in this example. “Other” distinguishes units associated
only with below-support themes from units that meet no theme's threshold.
Upstream exclusions have their own counts. Review those counts alongside charts.

After reviewing the supporting turns, merge related topics using their IDs.

```python
reviewed_ids = ["topic-1", "topic-3"]  # Replace with the topics you reviewed.
curated = themes.merge(reviewed_ids, label="Installation and onboarding")
print(curated.provenance.topic_merges)
```

The returned result records its parent run and recomputes support from combined
memberships. Merged clouds use support-weighted averages of the terms retained
in the source result. The original result remains available for comparison.
The full SDK contract describes aggregation for each modelling method.
[SDK reference](../insights/README.md#typed-analysis-controls)

### Use BERTopic from Python

Add the optional extra to the Python project where you run the SDK. Mash's local
embedding model must already be installed.

```sh
uv add '/path/to/mash/insights[bertopic]'
```

Find semantic themes with an automatically chosen count and chart how many chats
belong to each theme over time.

```python
from mash import insights

with insights.connect() as mash:
    semantic_themes = mash.topics(
        topic_count="auto",
        controls=insights.AnalysisControls(topic_algorithm="bertopic"),
        embeddings=insights.LocalEmbeddings(),
        seed=42,
    )

weekly = semantic_themes.timeline().to_pandas()
weekly.pivot_table(
    index="period", columns="label", values="matched_units", fill_value=0
).plot.area()
print(len(semantic_themes.unclassified), "unclassified chats")
if semantic_themes.topics:
    theme = semantic_themes.topics[0]
    print(theme.label, theme.matched_units)
```

Automatic discovery needs at least five usable chats or turns. Raising the
minimum group size or minimum samples can require a larger selection. Some
selections produce no themes. Set an integer such as `topic_count=6` to request
a fixed count. BERTopic's chart values count assigned chats or turns. Supplying
your own categories uses the category descriptions and similarity scores.

### Inspect and style the result

Inspect the words associated with a theme when building your own visualization.

```python
theme = themes.topics[0]
for term in theme.terms:
    print(term.term, term.weight)
```

Each theme includes up to 25 weighted words or phrases. The weights measure
association within that theme and are normalized across its full vocabulary.
The returned terms can account for only part of that total. Results from older
versions may have an empty `terms` list. Run the analysis again to obtain
their weights. `themes.wordcloud(theme.id)` returns the same terms as rows with
a `wordcloud` chart hint. Word-cloud placement can vary with fonts and the
renderer. The measured weights and source references remain reproducible.

Color a cloud and emphasize one of its measured terms.

```python
theme = themes.topics[0]
presentation = insights.AnalysisPresentation(
    wordcloud_color_mode="multicolor",
    word_colors=[
        insights.WordColor(term=theme.terms[0].term, color="#85b8cc"),
    ],
)
styled = themes.with_presentation(presentation)
```

Color overrides match displayed words and phrases exactly, including case.
They travel with the result's provenance as presentation settings, and the
dashboard draws the cloud with them. Changing colors keeps the existing result.

Use typed controls to clean the input and require meaningful support.

```python
controls = insights.AnalysisControls(
    topic_algorithm="bertopic",
    exclude_subagents=True,
    exclude_repeated_paragraphs=True,
    exclude_runtime_notices=True,
    exclude_paths=True,
    label_exclude_terms=["please"],
    qualification=insights.TopicQualification(
        min_chats=3, min_days=2, min_weight=0.2,
    ),
)
with insights.connect() as mash:
    themes = mash.topics(
        scope=scope, topic_count=6, controls=controls, seed=42,
    )

for theme in themes.topics:
    print(theme.label, theme.qualification)
```

Provide categories and inspect their matching conversations.

```python
controls = insights.AnalysisControls(
    categories=[
        insights.AnalysisCategory(
            id="search",
            name="Search performance",
            description="Improving retrieval, indexing speed and storage.",
            examples=["Reducing the time to refresh an index"],
        ),
        insights.AnalysisCategory(
            id="interface",
            name="Product interface",
            description="Improving navigation, layout and transcript reading.",
        ),
    ],
    category_threshold=0.35,
)
with insights.connect() as mash:
    categories = mash.topics(scope=scope, controls=controls, seed=42)

print(categories.score_kind)  # cosine_similarity
print(len(categories.unclassified))
examples = categories.members(categories.topics[0].id, limit=20)
```

Add a focus with
`focus=insights.SemanticFocus(description="Search performance", min_similarity=0.3)`
inside `AnalysisControls`. Thresholds are explicit settings to review against
your own conversations.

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

points = groups.map().to_pandas()
points.plot.scatter(x="x", y="y", c=points["cluster_id"].astype("category").cat.codes)
```

Use `insights.connect(nodes=["laptop", "workstation"])` to select machines
or omit `nodes` for your authorized group.
`mash.preview_analysis(scope=scope)` reports selection coverage before fitting
a model. An explicit `sample_size` requests a seeded sample, recorded in the
result's coverage. Historical NMF/LDA theme weights describe each item's mixture of
subjects. A chat active in several weeks contributes to each of those weeks.

The SDK records the algorithm, settings, source revisions and software versions
with each result. Each chart result carries its rows and a `visualization`
hint that any renderer can draw; the SDK draws nothing itself. For an image
file, open the result in the dashboard's **Themes** and select **SVG**.
Continue with the [SQL and chart examples](insights.md#use-python).
