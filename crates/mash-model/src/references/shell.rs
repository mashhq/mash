//! A small POSIX shell reader for recorded commands: words, command lists,
//! subshells and here-documents. It never expands anything. A word holding a
//! substitution or variable is kept as unknown, and control flow (`if`,
//! `for`, functions, `{ }` groups) makes the whole command unreadable, so a
//! caller can only act on commands whose meaning is literal.

/// One simple command: its words, `None` for a word that is not literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Simple {
    pub words: Vec<Option<String>>,
    /// Subshell depth: a `cd` inside `( )` does not outlive it.
    pub depth: usize,
    /// Run only after the command before it succeeded (`&&`).
    pub joined: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Command(Simple),
    /// `)` closing a subshell opened at this depth.
    Close(usize),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// Delimiters of here-documents whose bodies start at the next newline.
    pending: Vec<(String, bool)>,
}

const KEYWORDS: [&str; 14] = [
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "function", "select",
];

/// The command list, or `None` when it cannot be read literally.
pub(crate) fn parse(text: &str) -> Option<Vec<Item>> {
    if text.len() > 64 * 1024 {
        return None;
    }
    let mut reader = Reader {
        text,
        at: 0,
        pending: Vec::new(),
    };
    let mut items = Vec::new();
    let mut words: Vec<Option<String>> = Vec::new();
    let mut depth = 0usize;
    let mut joined = false;
    let flush =
        |words: &mut Vec<Option<String>>, items: &mut Vec<Item>, depth: usize, joined: bool| {
            // Leading NAME=value assignments only set the command's environment.
            let start = words
                .iter()
                .position(|word| !word.as_deref().is_some_and(assignment))
                .unwrap_or(words.len());
            if start < words.len() {
                items.push(Item::Command(Simple {
                    words: words.split_off(start),
                    depth,
                    joined,
                }));
            }
            words.clear();
        };
    loop {
        reader.blanks();
        let Some(ch) = reader.peek() else { break };
        match ch {
            '\n' => {
                reader.at += 1;
                // A line ending in `&&` continues the list.
                if !words.is_empty() {
                    flush(&mut words, &mut items, depth, joined);
                    joined = false;
                }
                reader.bodies()?;
            }
            ';' | '&' | '|' => {
                reader.at += 1;
                let double =
                    matches!(reader.peek(), Some(next) if next == ch || (ch == '|' && next == '&'));
                if double {
                    reader.at += 1;
                }
                flush(&mut words, &mut items, depth, joined);
                joined = ch == '&' && double;
            }
            '(' if words.is_empty() => {
                reader.at += 1;
                depth += 1;
                joined = false;
            }
            ')' => {
                reader.at += 1;
                flush(&mut words, &mut items, depth, joined);
                joined = false;
                depth = depth.checked_sub(1)?;
                items.push(Item::Close(depth + 1));
            }
            '(' | '{' | '}' => return None,
            '#' => {
                while let Some(c) = reader.peek().filter(|c| *c != '\n') {
                    reader.at += c.len_utf8();
                }
            }
            '<' | '>' => reader.redirect()?,
            _ => {
                // A file descriptor number directly before a redirection.
                let rest = &text[reader.at..];
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 && rest[digits..].starts_with(['<', '>']) {
                    reader.at += digits;
                    reader.redirect()?;
                    continue;
                }
                let word = reader.word()?;
                if words.is_empty() && word.as_deref().is_some_and(|w| KEYWORDS.contains(&w)) {
                    return None;
                }
                words.push(word);
            }
        }
    }
    if depth != 0 || !reader.pending.is_empty() {
        return None;
    }
    flush(&mut words, &mut items, depth, joined);
    Some(items)
}

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !name.as_bytes()[0].is_ascii_digit()
    })
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn blanks(&mut self) {
        loop {
            let rest = &self.text[self.at..];
            if rest.starts_with([' ', '\t', '\r']) {
                self.at += 1;
            } else if rest.starts_with("\\\n") {
                self.at += 2;
            } else {
                break;
            }
        }
    }

    /// `<`, `>`, `>>`, `>&2`, `<<<`, `<<EOF`: the target is not a word.
    fn redirect(&mut self) -> Option<()> {
        let rest = &self.text[self.at..];
        if let Some(after) = rest.strip_prefix("<<").filter(|r| !r.starts_with('<')) {
            self.at += 2;
            let strip = after.starts_with('-');
            if strip {
                self.at += 1;
            }
            self.blanks();
            let start = self.at;
            let word = self.word()?;
            let raw = &self.text[start..self.at];
            let delimiter = word.unwrap_or_else(|| raw.replace(['\'', '"', '\\'], ""));
            if delimiter.is_empty() {
                return None;
            }
            self.pending.push((delimiter, strip));
            return Some(());
        }
        while self
            .peek()
            .is_some_and(|c| matches!(c, '<' | '>' | '&' | '|'))
        {
            self.at += 1;
        }
        self.blanks();
        // `>&2` and `2>&1` already ended at the descriptor.
        if self.peek().is_some_and(|c| c.is_ascii_digit()) && self.text[..self.at].ends_with('&') {
            while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '-') {
                self.at += 1;
            }
            return Some(());
        }
        self.word().map(|_| ())
    }

    /// Skip the bodies of here-documents opened on the line just ended.
    fn bodies(&mut self) -> Option<()> {
        for (delimiter, strip) in std::mem::take(&mut self.pending) {
            loop {
                if self.at >= self.text.len() {
                    return None;
                }
                let end = self.text[self.at..]
                    .find('\n')
                    .map_or(self.text.len(), |n| self.at + n);
                let line = &self.text[self.at..end];
                self.at = (end + 1).min(self.text.len());
                let line = if strip {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if line.trim_end_matches('\r') == delimiter {
                    break;
                }
            }
        }
        Some(())
    }

    /// One word; `Some(None)` when it holds an expansion.
    #[expect(clippy::option_option, reason = "unreadable versus non-literal")]
    fn word(&mut self) -> Option<Option<String>> {
        let mut text = String::new();
        let mut literal = true;
        while let Some(ch) = self.peek() {
            match ch {
                ' ' | '\t' | '\r' | '\n' | ';' | '&' | '|' | '<' | '>' | ')' => break,
                '(' => return None,
                '\\' => {
                    self.at += 1;
                    let next = self.peek()?;
                    self.at += next.len_utf8();
                    if next != '\n' {
                        text.push(next);
                    }
                }
                '\'' => {
                    let rest = &self.text[self.at + 1..];
                    let end = rest.find('\'')?;
                    text.push_str(&rest[..end]);
                    self.at += end + 2;
                }
                '"' => {
                    self.at += 1;
                    loop {
                        let ch = self.peek()?;
                        self.at += ch.len_utf8();
                        match ch {
                            '"' => break,
                            '\\' => {
                                let next = self.peek()?;
                                self.at += next.len_utf8();
                                if !matches!(next, '"' | '\\' | '$' | '`' | '\n') {
                                    text.push('\\');
                                }
                                if next != '\n' {
                                    text.push(next);
                                }
                            }
                            '$' => {
                                literal = false;
                                self.at -= 1;
                                self.expansion()?;
                            }
                            '`' => {
                                literal = false;
                                let end = self.text[self.at..].find('`')?;
                                self.at += end + 1;
                            }
                            _ => text.push(ch),
                        }
                    }
                }
                '$' => {
                    literal = false;
                    self.expansion()?;
                }
                '`' => {
                    literal = false;
                    self.at += 1;
                    let end = self.text[self.at..].find('`')?;
                    self.at += end + 1;
                }
                _ => {
                    text.push(ch);
                    self.at += ch.len_utf8();
                }
            }
        }
        Some(literal.then_some(text))
    }

    /// `$NAME`, `${…}`, `$(…)` or `$((…))`, skipped without reading.
    fn expansion(&mut self) -> Option<()> {
        self.at += 1;
        match self.peek() {
            Some('(') => {
                self.at += 1;
                self.balanced(')')
            }
            Some('{') => {
                self.at += 1;
                self.balanced('}')
            }
            _ => {
                while self.peek().is_some_and(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(c, '_' | '?' | '@' | '#' | '!' | '*' | '-')
                }) {
                    self.at += 1;
                }
                Some(())
            }
        }
    }

    /// Skip to the matching close, through quotes and here-documents.
    fn balanced(&mut self, close: char) -> Option<()> {
        let open = if close == ')' { '(' } else { '{' };
        let mut depth = 1usize;
        while let Some(ch) = self.peek() {
            match ch {
                '\\' => {
                    self.at += 1;
                    let next = self.peek()?;
                    self.at += next.len_utf8();
                    continue;
                }
                '\'' => {
                    let rest = &self.text[self.at + 1..];
                    self.at += rest.find('\'')? + 2;
                    continue;
                }
                '"' => {
                    self.at += 1;
                    loop {
                        let ch = self.peek()?;
                        self.at += ch.len_utf8();
                        match ch {
                            '"' => break,
                            '\\' => self.at += self.peek()?.len_utf8(),
                            '$' if self.peek() == Some('(') => {
                                self.at += 1;
                                self.balanced(')')?;
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                '<' if self.text[self.at..].starts_with("<<")
                    && !self.text[self.at..].starts_with("<<<") =>
                {
                    self.redirect()?;
                    continue;
                }
                '\n' => {
                    self.at += 1;
                    self.bodies()?;
                    continue;
                }
                _ if ch == open => depth += 1,
                _ if ch == close => {
                    depth -= 1;
                    if depth == 0 {
                        self.at += 1;
                        return Some(());
                    }
                }
                _ => {}
            }
            self.at += ch.len_utf8();
        }
        None
    }
}

/// `bash -lc 'command'` and its kin: the one command they run.
pub(super) fn unwrap(words: &[Option<String>]) -> Option<&str> {
    let [Some(shell), Some(flag), Some(command)] = words else {
        return None;
    };
    let shell = shell.rsplit('/').next().unwrap_or(shell);
    (matches!(shell, "bash" | "sh" | "zsh") && matches!(flag.as_str(), "-c" | "-lc"))
        .then_some(command.as_str())
}

#[cfg(test)]
mod tests;
