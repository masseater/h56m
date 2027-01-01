mod keywords;
mod literals;
mod plan;

use std::collections::HashMap;
use std::range::Range;
use std::sync::OnceLock;

use anyhow::Result;
use h56m_pattern::{FOLDED, Matcher};
use h56m_text::{joined, line_end, line_start, lines_after, lines_before};
use memchr::memmem;
use rayon::prelude::*;
use regex_automata::util::pool::Pool;

use keywords::Keywords;
use plan::{Anchors, Back, Chunk, Extent, LITERAL, Plan};

const CHUNK: usize = 1 << 16;
const FOLDED_BYTES: usize = 3;

#[derive(Default)]
struct Live {
    pass: u64,
    applies: bool,
    starts: Vec<usize>,
    windows: Vec<Range<usize>>,
    line: Range<usize>,
}

#[derive(Default)]
struct Work {
    pass: u64,
    live: Vec<Live>,
    marked: Vec<usize>,
}

type Works = Pool<Work, Box<dyn Fn() -> Work + Send + Sync>>;

struct Marker {
    rule: usize,
    order: usize,
}

enum Seeds<'a> {
    Starts(Vec<usize>),
    Windows(Vec<Range<usize>>),
    Anchors(&'a Anchors),
    Whole,
}

type Clue<'a> = (usize, Option<(&'a Regex, Seeds<'a>)>);

pub struct Matches {
    pub rule: usize,
    pub ranges: Vec<Range<usize>>,
}

pub struct Wanted {
    pub keywords: Vec<String>,
    pub regex: Option<Matcher>,
    pub is_reported: bool,
}

pub struct Text<'a> {
    bytes: &'a [u8],
    folded: OnceLock<Vec<usize>>,
}

impl<'a> Text<'a> {
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            folded: OnceLock::new(),
        }
    }

    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[must_use]
    pub const fn is_long(&self) -> bool {
        self.bytes.len() > CHUNK
    }

    fn folded(&self) -> &[usize] {
        self.folded
            .get_or_init(|| by_chunk(self.bytes, FOLDED_BYTES - 1, folded_in).concat())
    }
}

struct Regex {
    matcher: Matcher,
    plan: OnceLock<Plan>,
}

struct Rule {
    keywords: Vec<String>,
    regex: Option<Regex>,
}

impl Rule {
    fn plan<'a>(&self, regex: &'a Regex) -> &'a Plan {
        let build = || Plan::new(regex.matcher.hir(), &self.keywords);
        regex.plan.get_or_init(build)
    }
}

pub struct Search {
    rules: Vec<Rule>,
    keywords: Keywords,
    is_ascii: bool,
    longest: usize,
    markers: Vec<Vec<Marker>>,
    always: Vec<usize>,
    works: Works,
}

fn by_chunk<T: Send>(
    text: &[u8],
    reach: usize,
    read: impl Fn(usize, &[u8]) -> T + Send + Sync,
) -> Vec<T> {
    let read = |index: usize| {
        let at = index * CHUNK;
        read(at, &text[at..text.len().min(at + CHUNK + reach)])
    };
    let count = text.len().div_ceil(CHUNK);
    if count > 1 {
        (0..count).into_par_iter().map(read).collect()
    } else {
        (0..count).map(read).collect()
    }
}

fn lowered(text: &[u8]) -> Vec<u8> {
    let mut lowered = text.to_ascii_lowercase();
    let mut at = 0;
    for part in text.utf8_chunks() {
        for letter in part.valid().chars() {
            let place = at..at + letter.len_utf8();
            at = place.end;
            let mut lower = letter.to_lowercase();
            if let (Some(lower), None) = (lower.next(), lower.next())
                && lower.len_utf8() == place.len()
            {
                lower.encode_utf8(&mut lowered[place]);
            }
        }
        at += part.invalid().len();
    }
    lowered
}

fn folded_in(at: usize, chunk: &[u8]) -> Vec<usize> {
    if chunk.is_ascii() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for letter in FOLDED {
        let letter = String::from(letter);
        let places = memmem::find_iter(chunk, &letter).filter(|place| *place < CHUNK);
        found.extend(places.map(|place| at + place));
    }
    found
}

fn behind(ends: &[usize], reach: usize) -> Vec<Range<usize>> {
    let ranges = ends.iter().map(|end| end.saturating_sub(reach)..end + 1);
    joined(ranges.map(Range::from))
}

fn anchored(text: &[u8], folded: &[usize], all: &[&Anchors]) -> Vec<Vec<usize>> {
    let mut found: Vec<Vec<usize>> = all
        .iter()
        .map(|anchors| {
            let reach = anchors.reach + FOLDED_BYTES * LITERAL;
            behind(folded, reach).into_iter().flatten().collect()
        })
        .collect();
    if all.is_empty() {
        return found;
    }
    let chunks = by_chunk(text, LITERAL - 1, |at, chunk| {
        let lowered = &chunk.to_ascii_lowercase();
        let chunk = Chunk { text, at, lowered };
        let each = all.iter().map(|anchors| {
            let mut starts = Vec::new();
            anchors.starts(&chunk, &mut starts);
            starts
        });
        each.collect::<Vec<_>>()
    });
    for chunk in chunks {
        for (found, starts) in found.iter_mut().zip(chunk) {
            found.extend(starts);
        }
    }
    found
}

fn window(
    text: &[u8],
    (before, after): (Extent, Extent),
    (first, last): (usize, usize),
) -> Range<usize> {
    Range {
        start: before.bytes.map_or_else(
            || lines_before(text, first, before.lines.unwrap_or(0)),
            |bytes| first.saturating_sub(bytes as usize),
        ),
        end: after.bytes.map_or_else(
            || lines_after(text, last, after.lines.unwrap_or(0)),
            |bytes| text.len().min(last + bytes as usize),
        ),
    }
}

impl Live {
    fn offer(&mut self, text: &[u8], plan: &Plan, word: usize, at: usize) {
        match plan {
            Plan::Whole | Plan::Anchors(_) => {}
            Plan::Starts(backs) => {
                self.starts.extend(
                    backs
                        .iter()
                        .filter(|found| found.word == word)
                        .filter_map(|Back { back, .. }| at.checked_sub(*back)),
                );
            }
            Plan::Window(before, after) => self.widen(text, *before, *after, at),
        }
    }

    fn widen(&mut self, text: &[u8], before: Extent, after: Extent, at: usize) {
        if before.bytes.is_none() || after.bytes.is_none() {
            let last = self.windows.last_mut().filter(|_| self.line.contains(&at));
            if let Some(last) = last {
                if let Some(bytes) = before.bytes {
                    last.start = last.start.min(at.saturating_sub(bytes as usize));
                }
                if let Some(bytes) = after.bytes {
                    last.end = last.end.max(text.len().min(at + bytes as usize));
                }
                return;
            }
            self.line = (line_start(text, at)..line_end(text, at)).into();
        }
        self.windows.push(window(text, (before, after), (at, at)));
    }

    fn offer_folded(&mut self, text: &[u8], plan: &Plan, longest: usize, folded: &[usize]) {
        let places = |reach: usize| behind(folded, reach * FOLDED_BYTES).into_iter();
        match plan {
            Plan::Whole | Plan::Anchors(_) => {}
            Plan::Starts(backs) => {
                let deepest = backs.iter().map(|found| found.back).max();
                let starts = places(longest + deepest.unwrap_or(0));
                self.starts.extend(starts.flatten());
            }
            Plan::Window(before, after) => {
                let windows = places(longest)
                    .map(|place| window(text, (*before, *after), (place.start, place.end - 1)));
                self.windows.extend(windows);
            }
        }
    }

    fn seeds<'a>(&mut self, plan: &'a Plan) -> Seeds<'a> {
        match plan {
            Plan::Whole => Seeds::Whole,
            Plan::Anchors(anchors) => Seeds::Anchors(anchors),
            Plan::Starts(_) => Seeds::Starts(std::mem::take(&mut self.starts)),
            Plan::Window(..) => Seeds::Windows(joined(std::mem::take(&mut self.windows))),
        }
    }
}

impl Work {
    fn enter(&mut self, rule: usize, applies: impl Fn(usize) -> bool) -> Option<&mut Live> {
        let live = &mut self.live[rule];
        if live.pass != self.pass {
            live.pass = self.pass;
            live.applies = applies(rule);
            live.starts.clear();
            live.windows.clear();
            live.line = Range::default();
            if live.applies {
                self.marked.push(rule);
            }
        }
        live.applies.then_some(live)
    }
}

fn hunted(matcher: &Matcher, text: &[u8], seeds: Seeds<'_>) -> Vec<Range<usize>> {
    match seeds {
        Seeds::Whole | Seeds::Anchors(_) => matcher.matches_in(text, [(0..text.len()).into()]),
        Seeds::Windows(windows) => matcher.matches_in(text, windows),
        Seeds::Starts(mut starts) => {
            starts.sort_unstable();
            starts.dedup();
            matcher.matches_at(text, &starts)
        }
    }
}

impl Search {
    pub fn new(wanted: impl IntoIterator<Item = Wanted>) -> Result<Self> {
        let mut rules: Vec<Rule> = Vec::new();
        let mut words: Vec<String> = Vec::new();
        let mut ids: HashMap<String, usize> = HashMap::new();
        let mut markers: Vec<Vec<Marker>> = Vec::new();
        let mut always = Vec::new();
        for (rule, wanted) in wanted.into_iter().enumerate() {
            let Wanted {
                keywords,
                regex,
                is_reported,
            } = wanted;
            let keywords: Vec<String> = keywords
                .iter()
                .map(|word| String::from_utf8_lossy(&lowered(word.as_bytes())).into_owned())
                .collect();
            if is_reported {
                if keywords.iter().any(String::is_empty) || keywords.is_empty() {
                    always.push(rule);
                }
                for (order, word) in keywords.iter().enumerate() {
                    if word.is_empty() || keywords[..order].contains(word) {
                        continue;
                    }
                    let id = *ids.entry(word.clone()).or_insert_with(|| {
                        words.push(word.clone());
                        markers.push(Vec::new());
                        words.len() - 1
                    });
                    markers[id].push(Marker { rule, order });
                }
            }
            let regex = regex.map(|matcher| Regex {
                matcher,
                plan: OnceLock::new(),
            });
            rules.push(Rule { keywords, regex });
        }
        let count = rules.len();
        Ok(Self {
            rules,
            is_ascii: words.iter().all(|word| word.is_ascii()),
            longest: words.iter().map(String::len).max().unwrap_or(0),
            keywords: Keywords::new(words)?,
            markers,
            always,
            works: Pool::new(Box::new(move || Work {
                live: std::iter::repeat_with(Live::default).take(count).collect(),
                ..Work::default()
            })),
        })
    }

    #[must_use]
    pub fn matcher(&self, rule: usize) -> Option<&Matcher> {
        self.rules[rule].regex.as_ref().map(|regex| &regex.matcher)
    }

    #[must_use]
    pub fn matches_of(&self, rule: usize, text: &Text<'_>) -> Vec<Range<usize>> {
        let rule = &self.rules[rule];
        let Some(regex) = &rule.regex else {
            return Vec::new();
        };
        let seeds = match rule.plan(regex) {
            Plan::Anchors(anchors) => {
                Seeds::Starts(anchored(text.bytes, text.folded(), &[anchors]).concat())
            }
            _ => Seeds::Whole,
        };
        hunted(&regex.matcher, text.bytes, seeds)
    }

    fn words(&self, text: &[u8]) -> Vec<(usize, usize)> {
        let read = |offset: usize, chunk: &[u8]| {
            let mut found = Vec::new();
            let chunk = if self.is_ascii {
                chunk.to_ascii_lowercase()
            } else {
                lowered(chunk)
            };
            self.keywords.each(&chunk, |word, at| {
                if at < CHUNK {
                    found.push((word, offset + at));
                }
            });
            found
        };
        by_chunk(text, self.longest, read).concat()
    }

    fn clues(&self, text: &Text<'_>, applies: &impl Fn(usize) -> bool) -> Vec<Clue<'_>> {
        let Self { rules, .. } = self;
        let (folded, text) = (text.folded(), text.bytes);
        let words = self.words(text);
        let mut work = self.works.get();
        work.pass += 1;
        work.marked.clear();
        for (word, at) in words {
            for Marker { rule, order } in &self.markers[word] {
                if let Some(live) = work.enter(*rule, applies)
                    && let Some(regex) = &rules[*rule].regex
                {
                    live.offer(text, rules[*rule].plan(regex), *order, at);
                }
            }
        }
        for rule in &self.always {
            work.enter(*rule, applies);
        }
        let Work { live, marked, .. } = &mut *work;
        marked.sort_unstable();
        let clues = marked.iter().map(|id| {
            let (rule, live) = (&rules[*id], &mut live[*id]);
            let clue = rule.regex.as_ref().map(|regex| {
                let plan = rule.plan(regex);
                live.offer_folded(text, plan, self.longest, folded);
                (regex, live.seeds(plan))
            });
            (*id, clue)
        });
        clues.collect()
    }

    pub fn matches(&self, text: &Text<'_>, applies: impl Fn(usize) -> bool) -> Vec<Matches> {
        let mut clues = self.clues(text, &applies);
        let anchors = clues.iter().filter_map(|(_, clue)| match clue {
            Some((_, Seeds::Anchors(anchors))) => Some(*anchors),
            _ => None,
        });
        let anchors: Vec<&Anchors> = anchors.collect();
        let mut starts = anchored(text.bytes, text.folded(), &anchors).into_iter();
        for (_, clue) in &mut clues {
            if let Some((_, seeds @ Seeds::Anchors(_))) = clue {
                *seeds = Seeds::Starts(starts.next().unwrap_or_default());
            }
        }
        let hunt = |(rule, clue): Clue<'_>| {
            let Some((regex, seeds)) = clue else {
                let ranges = Vec::new();
                return Some(Matches { rule, ranges });
            };
            let ranges = hunted(&regex.matcher, text.bytes, seeds);
            (!ranges.is_empty()).then_some(Matches { rule, ranges })
        };
        if text.is_long() {
            clues.into_par_iter().filter_map(hunt).collect()
        } else {
            clues.into_iter().filter_map(hunt).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::range::Range;

    use fastrand::Rng;
    use regex::Regex;

    use super::{CHUNK, Matcher, Plan, Search, Text, Wanted, behind};

    const WORDS: [&[&str]; 5] = [
        &["key"],
        &["key", "token"],
        &["sk", "token"],
        &["sky", "k"],
        &["key", "a\nb"],
    ];
    const BEFORE: [&str; 13] = [
        "",
        "[a-z.]{0,3}",
        "[a-z]*",
        "[^\n]*",
        "[ \n]?",
        "[a-z]+[ \n]",
        "(?:x\n)?",
        "(?s:.{0,4})",
        "<[a-z ]{0,4}",
        "(?m:^)",
        "[sk]",
        "[xy]",
        "[a-z]*[sk]{2}",
    ];
    const AFTER: [&str; 9] = [
        "",
        "[a-z ]{0,5}[0-9]",
        "[^\n]*=[0-9]{2}",
        "[ \n]*=",
        "(?:\n[a-z]*)?",
        "[^=]*=",
        "=\n?[0-9]",
        "[ \n]{0,2}[xy]*",
        "(?m:$)",
    ];
    const CLASSES: [&str; 10] = [
        "[<=]", "[a-z]", "[0-9]", "[xy1]", "[sk]", "[^\n]", "[\n ]", "[é=]", "(?s:.)", "[<-?]",
    ];
    const COUNTS: [&str; 9] = [
        "?", "*", "+", "{2}", "{0,2}", "{1,3}", "{2,}", "{0,9}", "{1}",
    ];
    const PARTS: [&str; 24] = [
        "key", "token", "sk", "KEY", "s", "k", "\u{17f}", "\u{212a}", "\n", "\n", " ", " ", "=",
        "=", "1", "12", "x", "y", ".", "<", "a", "a\nb", "é", "abc",
    ];

    fn branch(random: &mut Rng, words: &[&str]) -> String {
        let before = random.choice(BEFORE).unwrap();
        let after = random.choice(AFTER).unwrap();
        let branch = format!("{before}(?:{}){after}", words.join("|"));
        if random.usize(..8) == 0 {
            format!("(?:{branch})+")
        } else {
            branch
        }
    }

    fn pattern(random: &mut Rng, words: &[&str]) -> String {
        let flag = random.choice(["", "(?i)"]).unwrap();
        let branches = 1 + random.usize(..2);
        let branches: Vec<String> = (0..branches).map(|_| branch(random, words)).collect();
        format!("{flag}(?:{})", branches.join("|"))
    }

    fn piece(random: &mut Rng, words: &[&str], depth: usize) -> String {
        let count = 1 + random.usize(..3);
        let kind = random.usize(..if depth == 0 { 3 } else { 6 });
        let mut inner = |between: &str| {
            let pieces = (0..count).map(|_| piece(random, words, depth - 1));
            format!("(?:{})", pieces.collect::<Vec<_>>().join(between))
        };
        match kind {
            0 => format!("(?:{})", words.join("|")),
            1 => random.choice(PARTS).unwrap().replace('.', r"\."),
            2 => (*random.choice(CLASSES).unwrap()).to_owned(),
            3 => inner("|"),
            4 => inner(""),
            _ => format!("{}{}", inner(""), random.choice(COUNTS).unwrap()),
        }
    }

    fn plain(regex: &Regex, text: &str) -> Vec<Range<usize>> {
        let found = regex.find_iter(text);
        found.map(|one| one.range().into()).collect()
    }

    fn wanted(pattern: &str, words: &[&str]) -> Wanted {
        Wanted {
            keywords: words.iter().map(|word| (*word).to_owned()).collect(),
            regex: Some(Matcher::read(pattern).unwrap()),
            is_reported: true,
        }
    }

    struct Alone(Search);

    impl Alone {
        fn new(pattern: &str, words: &[&str]) -> Self {
            Self(Search::new([wanted(pattern, words)]).unwrap())
        }

        fn found(&self, text: &str) -> Vec<Range<usize>> {
            let found = self.0.matches(&Text::new(text.as_bytes()), |_| true);
            found.into_iter().flat_map(|found| found.ranges).collect()
        }

        fn kind(&self) -> usize {
            let rule = &self.0.rules[0];
            match rule.plan(rule.regex.as_ref().unwrap()) {
                Plan::Starts(_) => 0,
                Plan::Anchors(_) => 1,
                Plan::Window(..) => 2,
                Plan::Whole => 3,
            }
        }
    }

    fn joined(random: &mut Rng, count: usize) -> String {
        (0..count).map(|_| random.choice(PARTS).unwrap()).collect()
    }

    #[test]
    fn a_rule_finds_what_its_regex_finds_in_the_whole_text() {
        let mut random = Rng::with_seed(17);
        let mut kinds = [0; 4];
        for round in 0..3_000 {
            let words = WORDS[random.usize(..WORDS.len())];
            let pattern = if round % 2 == 0 {
                pattern(&mut random, words)
            } else {
                let flag = random.choice(["", "(?i)"]).unwrap();
                format!("{flag}{}", piece(&mut random, words, 3))
            };
            let regex = Regex::new(&pattern).unwrap();
            let alone = Alone::new(&pattern, words);
            for _ in 0..12 {
                let count = 1 + random.usize(..24);
                let text = joined(&mut random, count);
                let lowered = text.to_ascii_lowercase();
                let expected = if words.iter().any(|word| lowered.contains(word)) {
                    plain(&regex, &text)
                } else {
                    Vec::new()
                };
                assert_eq!(alone.found(&text), expected, "{pattern:?} {text:?}");
                kinds[alone.kind()] += usize::from(!expected.is_empty());
            }
        }
        assert!(kinds.iter().all(|matched| *matched > 50), "{kinds:?}");
    }

    #[test]
    fn a_keyword_matches_in_any_case() {
        for (pattern, word, text) in [
            ("Пароль=[0-9]", "Пароль", "Пароль=1"),
            ("(?i)пароль=[0-9]", "пароль", "é ПАРОЛЬ=1"),
            ("(?i)é(?:key|ß)=[0-9]", "ÉKey", "x ékEY=1"),
            ("İd=[0-9]", "İD", "İd=1"),
            ("AKIA[0-9]", "AKIA", "AKIA1"),
        ] {
            let alone = Alone::new(pattern, &[word]);
            let expected = plain(&Regex::new(pattern).unwrap(), text);
            assert_eq!(expected.len(), 1, "{pattern}");
            assert_eq!(alone.found(text), expected, "{pattern}");
            let far = format!("{}{text}", "é".repeat(CHUNK / 2 - 1));
            assert_eq!(alone.found(&far).len(), 1, "{pattern}");
        }
        assert_eq!(Alone::new("x", &["Пароль"]).found("x парол"), []);
    }

    #[test]
    fn a_match_starts_at_its_first_character_whichever_keyword_comes_first() {
        for (pattern, words, text, start) in [
            (
                r"[a-z.]{0,3}(?:key|token)[^\n]*=[0-9]{4}",
                &["key", "token"][..],
                ["token and key=1234", "key and token=1234"],
                0,
            ),
            (
                r"[a-z]+\skey=[0-9]{4}",
                &["key"],
                ["abc\nkey=1234", "abc key=1234"],
                0,
            ),
            (
                "(?i)[a-z]*token=[0-9]",
                &["token"],
                ["-abto\u{212a}en=1 token", "-abtoken=1"],
                1,
            ),
        ] {
            let alone = Alone::new(pattern, words);
            for text in text {
                let found = alone.found(text);
                let whole = plain(&Regex::new(pattern).unwrap(), text);
                assert_eq!(found, whole, "{text}");
                assert_eq!(found[0].start, start, "{text}");
            }
        }
    }

    #[test]
    fn a_match_across_two_chunks_is_found() {
        for (pattern, words) in [
            ("[xy]key", &["key"][..]),
            ("[a-z]{0,3}key[ \n]*=[0-9]", &["key"]),
            ("[0-9]{2}<zq[0-9]", &["1"]),
            ("[^\n]*key[^\n]*=1", &["key"]),
            ("\u{17f}(?i:k)", &["key"]),
        ] {
            let regex = Regex::new(pattern).unwrap();
            let alone = Alone::new(pattern, words);
            for place in CHUNK - 12..CHUNK + 3 {
                let rest = "\n".repeat(CHUNK + 100);
                let text = format!("{}xkey =1 12<zq3 \u{17f}k{rest}", "\n".repeat(place));
                let expected = plain(&regex, &text);
                assert_eq!(expected.len(), 1, "{pattern}");
                assert_eq!(alone.found(&text), expected, "{pattern} {place}");
            }
        }
    }

    #[test]
    fn many_letters_outside_ascii_that_fold_offer_each_start_once() {
        let folded: Vec<usize> = (0..1_000).map(|letter| 100 + letter * 2).collect();
        let starts: Vec<usize> = behind(&folded, 400).into_iter().flatten().collect();
        assert_eq!(starts, (0..=2_098).collect::<Vec<_>>());
        assert_eq!(behind(&[9, 20], 3), [(6..10).into(), (17..21).into()]);
    }

    #[test]
    fn the_caller_and_the_report_flag_choose_the_rules_and_a_rule_without_regex_needs_its_keyword()
    {
        let named = |word: &str| Wanted {
            regex: None,
            ..wanted("a", &[word])
        };
        let search = Search::new([
            wanted("key=[0-9]", &["key"]),
            named("key"),
            named("token"),
            Wanted {
                is_reported: false,
                ..wanted("=[0-9]", &["key"])
            },
            wanted("[0-9]", &[]),
        ])
        .unwrap();
        let text = Text::new(b"key=1 key");
        let found = |left_out: &[usize]| -> Vec<(usize, usize)> {
            let asked = RefCell::new(Vec::new());
            let found = search.matches(&text, |rule| {
                asked.borrow_mut().push(rule);
                !left_out.contains(&rule)
            });
            assert_eq!(asked.into_inner(), [0, 1, 4]);
            found
                .iter()
                .map(|one| (one.rule, one.ranges.len()))
                .collect()
        };
        assert_eq!(found(&[]), [(0, 1), (1, 0), (4, 1)]);
        assert_eq!(found(&[0, 4]), [(1, 0)]);
        assert_eq!(search.matches_of(3, &text), [(3..5).into()]);
        assert_eq!(search.matches_of(1, &text), []);
        assert!(search.matcher(1).is_none());
    }
}
