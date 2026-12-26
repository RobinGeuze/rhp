//! `clock = true` in a corpus: the times an engine took from the clock during
//! its run are masked, and only those. A date that was in the app's data
//! before the run stays as it is, so an engine that prints another one does
//! not match, which a mask over every date would hide.

use super::{regex, Regex};
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The furthest expiry or schedule recognized as counted from the run.
const HORIZON: i64 = 400 * 86400;
/// A time this soon after the run's end is one of the run too: something it
/// scheduled "in five seconds" is after the end of one engine's run and
/// within the other's.
const SOON: i64 = 300;

/// When one engine's run started and ended (Unix times).
#[derive(Clone, Copy, Debug)]
pub(super) struct Window {
    pub(super) start: i64,
    pub(super) end: i64,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Window {
    /// Start a run right after a full second, so that no time from before
    /// the run (the warm-up's) can be in it.
    pub(super) fn open() -> Window {
        let into = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_millis());
        std::thread::sleep(Duration::from_millis(u64::from(1001 - into)));
        Window {
            start: now(),
            end: 0,
        }
    }

    pub(super) fn close(&mut self) {
        self.end = now();
    }
}

pub(super) struct Clock {
    window: Window,
    other: Window,
    /// The longer of the two engines' runs: both must tag alike.
    span: i64,
    /// The times in the app's state before the run ([`Clock::know`]): a
    /// schedule the warm-up stored can be a round offset from the run by
    /// chance.
    known: BTreeSet<i64>,
    epoch: Regex,
    datetime: Regex,
    rfc: Regex,
    minute: Regex,
    day_minute: Regex,
    minute_day: Regex,
    digits: Regex,
}

impl Clock {
    pub(super) fn new(window: Window, other: Window) -> Clock {
        let re = |p: &str| regex(p).expect("builtin regex");
        Clock {
            window,
            other,
            span: (window.end - window.start).max(other.end - other.start),
            known: BTreeSet::new(),
            epoch: re(
                r"(?:(?<=%[0-9A-F]{2})|(?<![0-9A-Za-z.]))(1[789]\d{8})(?:\.\d+)?(?![0-9A-Za-z])",
            ),
            datetime: re(
                r"(?<!\d)(20\d\d)-(\d\d)-(\d\d)(?:T|t| |\+|%20)(\d\d)(?::|%3A)(\d\d)(?::|%3A)(\d\d)(?:\.\d+)?(?!\d)",
            ),
            rfc: re(
                r"(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun), (\d\d)[ -](Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[ -](20\d\d) (\d\d):(\d\d):(\d\d)",
            ),
            minute: re(
                r"(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]* (\d\d?), (20\d\d),?(?: at| @)? (\d\d?):(\d\d) ([ap])m",
            ),
            day_minute: re(
                r"(?<!\d)(\d\d?) (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]* (20\d\d),?(?: -| at)? (\d\d):(\d\d)(?![:\d])",
            ),
            minute_day: re(
                r"(?<![\d:])(\d\d):(\d\d), (\d\d?) (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]* (20\d\d)",
            ),
            digits: re(r"(?<!\d)(20\d\d)([01]\d)([0-3]\d)([0-2]\d)([0-5]\d)([0-5]\d)(?!\d)"),
        }
    }

    /// The mask for the time `t`: `NOW` within the run (or [`SOON`] after), `NOW+<seconds>` a
    /// whole number of minutes, hours or days after a time in it (`LATER`
    /// when the runs are too long to tell which); `None` for any other. A
    /// time without seconds is any of the `slack` seconds after `t` too.
    fn tag(&self, t: i64, slack: i64) -> Option<String> {
        let Window { start, end } = self.window;
        if self.known.range(t..=t + slack).next().is_some() {
            // One that lies within a run can't be told from the run's own
            // times: masked for both engines, whichever run it is in.
            let within = |w: Window| w.start <= t + slack && t <= w.end + SOON;
            return (within(self.window) || within(self.other)).then(|| "NOW".into());
        }
        if t + slack < start || t > end + HORIZON {
            return None;
        }
        if t <= end + SOON {
            return Some("NOW".into());
        }
        if self.span >= 55 {
            return Some("LATER".into());
        }
        [86400, 3600, 60].into_iter().find_map(|unit| {
            let ahead = (t + slack - start) / unit * unit;
            (ahead > 0 && t - ahead <= end).then(|| format!("NOW+{ahead}"))
        })
    }

    /// The times in `data`, a file from before the runs, are not the run's.
    pub(super) fn know(&mut self, data: &[u8]) {
        let mut found = Vec::new();
        self.scan(data, |t, _| {
            found.push(t);
            None
        });
        self.known.extend(found);
    }

    /// `data` with the run's times masked; `None` when it has none.
    pub(super) fn mask(&self, data: &[u8]) -> Option<Vec<u8>> {
        self.scan(data, |t, slack| self.tag(t, slack))
    }

    /// Replace each time in `data` that `tag` (given it, and how many
    /// seconds it can stand for beyond that) names.
    fn scan(
        &self,
        data: &[u8],
        mut tag: impl FnMut(i64, i64) -> Option<String>,
    ) -> Option<Vec<u8>> {
        type Parse = fn(&[&str]) -> Option<i64>;
        let kinds: [(&Regex, &str, Parse); 7] = [
            (&self.epoch, "", |g| g[0].parse().ok()),
            (&self.datetime, "DT", |g| {
                utc(g[0], g[1].parse().ok()?, [g[2], g[3], g[4], g[5]])
            }),
            (&self.rfc, "DATE", |g| {
                utc(g[2], month(g[1])?, [g[0], g[3], g[4], g[5]])
            }),
            (&self.minute, "MINUTE", |g| {
                let h = g[3].parse::<i64>().ok()? % 12 + if g[5] == "p" { 12 } else { 0 };
                let h = h.to_string();
                utc(g[2], month(g[0])?, [g[1], &h, g[4], "0"])
            }),
            (&self.day_minute, "MINUTE", |g| {
                utc(g[2], month(g[1])?, [g[0], g[3], g[4], "0"])
            }),
            (&self.minute_day, "MINUTE", |g| {
                utc(g[4], month(g[3])?, [g[2], g[0], g[1], "0"])
            }),
            // MediaWiki's timestamps.
            (&self.digits, "TS", |g| {
                utc(g[0], g[1].parse().ok()?, [g[2], g[3], g[4], g[5]])
            }),
        ];
        let mut out = data.to_vec();
        let mut hit = false;
        for (re, kind, parse) in kinds {
            let mut next = Vec::with_capacity(out.len());
            let mut last = 0;
            for caps in re.captures_all(&out) {
                let Some((s, e)) = caps[0] else { continue };
                let groups: Vec<&str> = caps[1..]
                    .iter()
                    .map(|g| g.map_or("", |(s, e)| std::str::from_utf8(&out[s..e]).unwrap_or("")))
                    .collect();
                // A time without seconds stands for its whole minute.
                let slack = if kind == "MINUTE" { 59 } else { 0 };
                let tag = parse(&groups).and_then(|t| tag(t, slack));
                if let Some(tag) = tag {
                    next.extend_from_slice(&out[last..s]);
                    next.extend_from_slice(format!("<{kind}{tag}>").as_bytes());
                    last = e;
                    hit = true;
                }
            }
            next.extend_from_slice(&out[last..]);
            out = next;
        }
        hit.then_some(out)
    }
}

fn month(name: &str) -> Option<i64> {
    let at = "JanFebMarAprMayJunJulAugSepOctNovDec".find(name)?;
    Some(at as i64 / 3 + 1)
}

/// The Unix time of a UTC date; `rest` is day, hour, minute, second.
fn utc(year: &str, month: i64, rest: [&str; 4]) -> Option<i64> {
    let mut y: i64 = year.parse().ok()?;
    let n: Vec<i64> = rest.iter().filter_map(|v| v.parse().ok()).collect();
    let [d, h, m, s] = n[..] else { return None };
    // Days since 1970-01-01, counting years from March.
    y -= i64::from(month <= 2);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + d - 1;
    let days = 365 * y + y / 4 - y / 100 + y / 400 + doy - 719_468;
    Some(days * 86400 + h * 3600 + m * 60 + s)
}

#[cfg(test)]
mod tests;
