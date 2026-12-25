//! Places in a file, and the messages that point at them.

/// Part of a file, in bytes from its start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start: start as u32, end: end as u32 }
    }

    pub fn to(self, other: Span) -> Span {
        Span { start: self.start, end: other.end.max(self.start) }
    }

    pub fn text(self, source: &str) -> &str {
        source.get(self.start as usize..self.end as usize).unwrap_or("")
    }
}

/// Turns byte positions into line numbers.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    starts: Vec<u32>,
}

impl Lines {
    pub fn of(source: &str) -> Lines {
        let ends = source.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i as u32 + 1);
        Lines { starts: std::iter::once(0).chain(ends).collect() }
    }

    /// The line a position is on, counted from 1.
    pub fn line(&self, position: u32) -> u32 {
        self.starts.partition_point(|s| *s <= position) as u32
    }

    /// Where a line starts. Counted from 1, and past the last one it gives nothing.
    pub fn start(&self, line: u32) -> Option<u32> {
        self.starts.get(line.checked_sub(1)? as usize).copied()
    }

    /// Line and column, both counted from 1. The column counts bytes.
    pub fn line_and_column(&self, position: u32) -> (u32, u32) {
        let line = self.line(position);
        (line, position - self.starts[line as usize - 1] + 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    /// The name that `// ignore: name` uses to silence it.
    Warning(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub span: Span,
    pub level: Level,
    pub message: String,
}

impl Problem {
    pub fn error(span: Span, message: impl Into<String>) -> Problem {
        Problem { span, level: Level::Error, message: message.into() }
    }

    pub fn warning(span: Span, name: &'static str, message: impl Into<String>) -> Problem {
        Problem { span, level: Level::Warning(name), message: message.into() }
    }

    pub fn is_error(&self) -> bool {
        self.level == Level::Error
    }
}

/// The known word closest to a mistyped one, when it is close enough to be what was meant.
pub fn closest<'a>(word: &str, known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (word.chars().count() / 3).clamp(1, 3);
    // C# writes GetNode and Vector2I where Godot writes get_node and Vector2i: capitals and `_` are no mistakes.
    let plain = |name: &str| name.chars().filter(|c| *c != '_').flat_map(char::to_lowercase).collect::<Vec<char>>();
    let letters = plain(word);
    // One letter is close to every other one, so that says nothing.
    if letters.len() < 2 {
        return None;
    }
    let exact: Vec<char> = word.chars().collect();
    let far = |k: &'a str| -> Option<(usize, usize, &'a str)> {
        let name = plain(k);
        // People rarely get the first letter wrong: with another one, only a single mistake counts.
        let most = if name.first() == letters.first() { limit } else { 1 };
        let wrong = distance(&letters, &name, most);
        (wrong <= most).then(|| (wrong, distance(&exact, &k.chars().collect::<Vec<char>>(), exact.len()), k))
    };
    known.into_iter().filter(|k| *k != word).filter_map(far).min().map(|(_, _, k)| k)
}

/// How many letters to add, remove, change or swap. Gives `limit + 1` when it is more than the limit.
fn distance(a: &[char], b: &[char], limit: usize) -> usize {
    // A mistyped name is compared with thousands: most are ruled out by their length alone.
    if a.len().abs_diff(b.len()) > limit {
        return limit + 1;
    }
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let change = last[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            row[j] = change.min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        // A swap looks back two rows, so both have to be too far.
        if last.iter().chain(&row).all(|d| *d > limit) {
            return limit + 1;
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()].min(limit + 1)
}
