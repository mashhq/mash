# Change dashboard settings

Open **settings** in the dashboard to change which chats Ragabond reads and
how far back it reads. These settings belong to the computer running
the dashboard. If you haven’t set up Ragabond yet, [choose your first
histories](installation.md#connect-your-histories).

![Dashboard settings: the agent histories Ragabond reads, indexing, privacy and the assistant](../assets/screenshots/settings.webp)

## Choose which histories Ragabond reads

Under **agent histories**, use the switch beside each agent to choose which
histories Ragabond reads. The list shows locations Ragabond found on this computer
and any locations you already configured. Keep at least one history switched
on. To add another folder, [edit the history locations](configuration.md#choose-histories-and-an-age-limit).

Turning a source off stops future indexing from that source. Chats already
indexed stay searchable, including for agents that can access Ragabond. To limit
agent access, [remove an existing connection](agents.md#disconnect-an-agent).
To delete a specific chat from Ragabond, [remove the indexed chat](privacy.md#remove-a-chat).

## Change the history range

Under **indexing**, find **history range**. Choose **all history** to include
older chats still on disk, or choose **recent updates** (**recent only**
in older versions) and enter a number of days.

The range is based on when a history file or session was updated. A recently
updated chat can contain older messages. A shorter range applies to future
indexing. Chats that Ragabond already indexed stay searchable. To delete a
specific chat from Ragabond, [remove the indexed chat](privacy.md#remove-a-chat).

## Stop sharing new history

Stop the computer's watcher and disable the plugin's automatic catch-up
with `MASH_AUTO_INDEX=off` to pause all new uploads. Provider switches let
you exclude particular histories from future scans. A run already in
progress can finish with its admitted settings.

History already accepted by the service stays available. To remove it,
use the supported chat-forgetting or machine-retirement operation.
[Remove retained machine history](shared-index.md#remove-a-machine-or-let-a-rebuilt-one-publish-again)

## Save and apply changes

Saving updates the configuration file. Indexing uses the new choices on its
next run.

1. In the bar at the bottom, choose **Review changes** if you want to compare
   your choices with the saved settings. **Discard** clears unsaved changes.
2. Choose **Save to file**. Ragabond keeps the previous file beside the current
   one with `.previous` added to its name, usually `config.toml.previous`.
   If Ragabond says the file changed since you opened Settings, reload the page
   and make your changes again.
3. To index with the updated history choices now, run `mash index` on that
   computer. If a watcher is already running, it reads the saved settings on
   its next pass. If you started the watcher with a range override such as
   `--all-history`, restart it without that flag to use the saved range.
   [Keep history up to date](synchronization.md).

Connected agents use the saved settings on new Ragabond requests. Start a new
agent session after adding or removing its Ragabond connection.
[Connect or remove an agent](agents.md).

## Memory, privacy, Insights and Bondito

- Under **indexing**, **memory capture** controls whether the agent plugin
  can capture new decisions and preferences. Turning it off keeps existing
  memories available. [Memory capture settings](configuration.md#memory-capture).
- Under **privacy**, **hide credentials in results** masks recognizable
  credentials in replies. **hide credentials when publishing** masks them in
  history sent to your Ragabond service. The next index rereads sources whose
  capture policy changed. [Sensitive information](privacy.md#sensitive-information).
- Under **Insights**, **home time zone** is the zone [Your month](insights.md#your-month)
  counts months, days and hours in, on every device. Type or pick an IANA
  name such as `Europe/Berlin`; leave it empty to use this computer’s zone.
  [Insights' home time zone](configuration.md#insights-home-time-zone).
- Under **assistant**, you can switch **Bondito** on or off and choose a model if
  you’ve already set it up. The next question uses the saved choices.
  [Set up Bondito](bondito.md#set-up-bondito) or [see what it sends](bondito.md#what-bondito-sends).
- **Annotate chats**, under Bondito, lets the Ragabond service on this computer
  [annotate chats](insights.md#annotate-chats) with Bondito's model service when
  you start a run. The service takes the change up when it starts again: run
  `mash services start`, and the line under the switch says when it is still
  waiting. With it on, that line also shows this month's tokens and
  approximate cost.
- **Background annotation**, under it, lets that service
  [annotate chats by itself](insights.md#background-annotation) once they
  have been quiet for the time you choose, within the daily and monthly
  token limits you set. Save and run `mash services start`, then approve its
  estimate: nothing is sent before. The line under it says whether it is
  working, up to date, at its limit, waiting for approval or paused, and
  **Details** shows the chats it is sending, how many are left, today's and
  this month's spend, **Pause** or **Resume**, and the projects, agents and
  chats you left out.

## If settings are read-only

A dashboard set up for remote use accepts edits only when service access is
enabled. The same holds for the one change it makes to memory, a
[review of a memory that needs you](dashboard.md#memory-that-needs-you). To make changes on the host, run `mash dash` there and open its local
address, or edit the configuration file shown at the top of **settings**.
[Enable service access](services.md#enable-service-access) or
[edit your configuration](configuration.md).
