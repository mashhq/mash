//! What `compose up` is doing, shown as four numbered steps. The source is
//! Compose's `--progress json` events on standard error, one JSON object a
//! line: Docker Compose writes them, also when Podman runs it as its Compose
//! provider. A terminal gets one line rewritten in place with the time so far;
//! anything else gets a line as each step ends. The events are kept, without
//! the byte counts, as the start's log.
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::time::Duration;

/// The most of Compose's output kept for the log.
const LOG: usize = 256 * 1024;
/// The steps of a start with Compose. Checking the runtime is the first.
const STEPS: u8 = 4;

#[derive(Deserialize)]
struct Event {
    #[serde(default)]
    id: String,
    status: Option<Status>,
    text: Option<Text>,
    #[serde(default)]
    details: String,
    /// Bytes of a layer so far. Only some layers ever report a total, so no
    /// overall total is known.
    current: Option<u64>,
    /// Compose's closing error, with `message`.
    #[serde(default)]
    error: bool,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
enum Status {
    Working,
    Done,
    Error,
    #[serde(other)]
    Other,
}

/// The event texts progress is read from; Compose has more.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
enum Text {
    Downloading,
    Started,
    Running,
    Waiting,
    Healthy,
    Exited,
    Removed,
    #[serde(other)]
    Other,
}

#[derive(Default, Clone, Copy)]
struct Container {
    started: bool,
    ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Images,
    Containers,
    Health,
}

impl Step {
    const ALL: [Self; 3] = [Self::Images, Self::Containers, Self::Health];

    const fn number(self) -> u8 {
        match self {
            Self::Images => 2,
            Self::Containers => 3,
            Self::Health => 4,
        }
    }
}

/// What the events so far say.
#[derive(Default)]
pub(super) struct Progress {
    /// Each image Compose said it is pulling, and whether it has it.
    images: BTreeMap<String, bool>,
    /// The most bytes each layer reported while downloading.
    received: HashMap<String, u64>,
    containers: BTreeMap<String, Container>,
    /// Compose began waiting for health: every container it will start exists.
    awaited: bool,
    /// Compose's closing errors, and what failed on the way.
    errors: Vec<String>,
    failed: Vec<String>,
    log: String,
}

impl Progress {
    fn read(&mut self, line: &str) {
        // Podman's note about its Compose provider ends on the first event's
        // line, so an event starts at the first brace.
        let event = line.find('{').map(|start| &line[start..]);
        let Some(Ok(event)) = event.map(serde_json::from_str::<Event>) else {
            // A warning, or that note.
            self.keep(line);
            return;
        };
        if event.current.is_some() && event.status == Some(Status::Working) {
            if let (Some(Text::Downloading), Some(bytes)) = (event.text, event.current) {
                let most = self.received.entry(event.id).or_default();
                *most = bytes.max(*most);
            }
            return;
        }
        self.keep(line);
        if event.error {
            self.errors.push(event.message);
            return;
        }
        let failure = (event.status == Some(Status::Error)).then_some(event.details);
        if let Some(image) = event.id.strip_prefix("Image ") {
            let pulled = self.images.entry(image.to_owned()).or_default();
            *pulled |= event.status == Some(Status::Done);
        } else if let Some(name) = event.id.strip_prefix("Container ") {
            self.awaited |= event.text == Some(Text::Waiting);
            if event.text == Some(Text::Removed) {
                self.containers.remove(name);
            } else {
                let container = self.containers.entry(name.to_owned()).or_default();
                if event.status == Some(Status::Done) {
                    let ready = matches!(event.text, Some(Text::Healthy | Text::Exited));
                    container.ready |= ready;
                    container.started |=
                        ready || matches!(event.text, Some(Text::Started | Text::Running));
                }
            }
        }
        if let Some(details) = failure {
            self.failed.push(format!("{}: {details}", event.id));
        }
    }

    fn keep(&mut self, line: &str) {
        if !line.trim().is_empty() && self.log.len() + line.len() < LOG {
            self.log.push_str(line);
            self.log.push('\n');
        }
    }

    /// Compose's output without the byte counts, for the start's log.
    pub(super) fn log(&self) -> &str {
        &self.log
    }

    /// Why the start failed, in Compose's words, when it said.
    pub(super) fn failure(&self) -> Option<String> {
        let said = if self.errors.is_empty() {
            &self.failed
        } else {
            &self.errors
        };
        (!said.is_empty()).then(|| said.join("; "))
    }

    fn step(&self) -> Option<Step> {
        if self.containers.is_empty() {
            (!self.images.is_empty()).then_some(Step::Images)
        } else if self.images.values().any(|pulled| !pulled) {
            Some(Step::Images)
        } else if self.awaited && self.containers.values().all(|container| container.started) {
            Some(Step::Health)
        } else {
            Some(Step::Containers)
        }
    }

    fn megabytes(&self) -> Option<u64> {
        let bytes: u64 = self.received.values().sum();
        (bytes > 0).then_some(bytes / 1_000_000)
    }

    fn count(&self, counted: fn(&Container) -> bool) -> usize {
        self.containers
            .values()
            .filter(|container| counted(container))
            .count()
    }

    /// The step under way.
    fn doing(&self, step: Step) -> String {
        let containers = self.containers.len();
        match step {
            Step::Images => {
                let pulled = self.images.values().filter(|pulled| **pulled).count();
                let received = self
                    .megabytes()
                    .map_or_default(|megabytes| format!(", {megabytes} MB received"));
                format!(
                    "Downloading images: {pulled} of {} ready{received}",
                    self.images.len()
                )
            }
            Step::Containers => {
                let ready = match self.count(|container| container.ready) {
                    0 => String::new(),
                    ready => format!(", {ready} ready"),
                };
                format!(
                    "Starting containers: {} of {containers} started{ready}",
                    self.count(|container| container.started)
                )
            }
            Step::Health => format!(
                "Waiting for health checks: {} of {containers} ready",
                self.count(|container| container.ready)
            ),
        }
    }

    /// The step finished.
    fn did(&self, step: Step) -> String {
        match step {
            Step::Images if self.images.is_empty() => "Images already downloaded".to_owned(),
            Step::Images => {
                let received = self
                    .megabytes()
                    .map_or_default(|megabytes| format!(", {megabytes} MB"));
                format!("Downloaded {} images{received}", self.images.len())
            }
            Step::Containers => format!("Started {} containers", self.containers.len()),
            Step::Health => format!("{} containers ready", self.containers.len()),
        }
    }
}

fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The start's progress on `out`. `live` rewrites one line in place, for a
/// terminal; otherwise each step is a line once it ends.
pub(super) struct Display<W: Write> {
    out: W,
    live: bool,
    progress: Progress,
    step: Option<Step>,
    /// The line being rewritten, to leave it alone when nothing changed.
    shown: String,
    /// How many numbered steps the start has.
    steps: u8,
}

impl<W: Write> Display<W> {
    pub(super) fn new(out: W, live: bool) -> Self {
        Self::with_steps(out, live, STEPS)
    }

    /// A display for a start that has `steps` numbered steps of its own.
    pub(super) fn with_steps(out: W, live: bool, steps: u8) -> Self {
        Self {
            out,
            live,
            progress: Progress::default(),
            step: None,
            shown: String::new(),
            steps,
        }
    }

    /// A line for a display that is not rewritten in place: a step that will
    /// take a while has begun.
    #[cfg(unix)]
    pub(super) fn note(&mut self, text: &str) {
        if !self.live {
            self.line(text);
        }
    }

    /// A line that stays, replacing the one being rewritten.
    fn line(&mut self, text: &str) {
        let clear = if self.shown.is_empty() {
            ""
        } else {
            "\r\x1b[2K"
        };
        let _ = writeln!(self.out, "{clear}{text}");
        self.shown.clear();
    }

    /// A step that is under way, before any event says more.
    pub(super) fn doing(&mut self, number: u8, text: &str) {
        if self.live {
            self.rewrite(format!("[{number}/{}] {text}", self.steps));
        }
    }

    /// A step that ended.
    pub(super) fn did(&mut self, number: u8, text: &str, elapsed: Duration) {
        self.line(&format!(
            "[{number}/{}] {text} ({})",
            self.steps,
            clock(elapsed)
        ));
    }

    fn rewrite(&mut self, text: String) {
        if text != self.shown {
            let _ = write!(self.out, "\r\x1b[2K{text}");
            let _ = self.out.flush();
            self.shown = text;
        }
    }

    /// End every step before `next`, in order.
    fn advance(&mut self, next: Option<Step>, elapsed: Duration) {
        for step in Step::ALL {
            if self.step.is_none_or(|current| step >= current) && next.is_none_or(|n| step < n) {
                let text = self.progress.did(step);
                self.did(step.number(), &text, elapsed);
            }
        }
        self.step = next;
    }

    /// One line of Compose's standard error, or `None` for the clock alone.
    pub(super) fn event(&mut self, line: Option<&str>, elapsed: Duration) {
        if let Some(line) = line {
            self.progress.read(line);
        }
        // A container that appears late does not take the display back a step.
        let step = self.progress.step().max(self.step);
        if step != self.step {
            self.advance(step, elapsed);
            if !self.live && step == Some(Step::Images) {
                self.line(&format!("[2/{STEPS}] Downloading images"));
            }
        }
        if let (true, Some(step)) = (self.live, step) {
            self.rewrite(format!(
                "[{}/{STEPS}] {}  {}",
                step.number(),
                self.progress.doing(step),
                clock(elapsed)
            ));
        }
    }

    /// Compose ended. A start that worked ends its last steps and says how
    /// long it took; one that failed keeps the step it stopped at on screen.
    pub(super) fn finish(mut self, success: bool, elapsed: Duration) -> Progress {
        if success {
            if self.progress.step().is_some() {
                self.advance(None, elapsed);
            }
            let seconds = elapsed.as_secs();
            let took = if seconds < 60 {
                format!("{seconds} s")
            } else {
                format!("{} min {} s", seconds / 60, seconds % 60)
            };
            self.line(&format!(
                "The Mash service is ready. Starting it took {took}."
            ));
        } else if !self.shown.is_empty() {
            let _ = writeln!(self.out);
        }
        self.progress
    }
}

#[cfg(test)]
mod tests;
